use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Mutex;

use async_trait::async_trait;

use super::*;
use crate::account::{Account, AccountKind, SignIn};
use crate::cancel::Cancel;
use crate::ext::{Extension, Registrar};
use crate::launch::Via;
use crate::patchwork::tests::{NoDeployer, new_game};
use crate::paths::Paths;
use crate::provision::JavaLaunch;

/// Serves each of `files` (by path) to any number of requests, returning
/// the server's URL.
pub(crate) fn serve(files: &'static [(&'static str, &'static [u8])]) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut request = [0; 1024];
            let n = stream.read(&mut request).unwrap();
            let request = String::from_utf8_lossy(&request[..n]);
            let path = request.split_whitespace().nth(1).unwrap_or("");
            match files.iter().find(|(p, _)| *p == path) {
                Some((_, body)) => {
                    write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    )
                    .unwrap();
                    stream.write_all(body).unwrap();
                }
                None => write!(
                    stream,
                    "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                )
                .unwrap(),
            }
        }
    });
    url
}

const JAR: &[u8] = b"game jar";
const JAVA: &[u8] = b"#!/bin/sh\n";

/// Sets the game up as whatever version the profile picks, with a jar and
/// a Java from `url`. A version of `bad` gets a jar whose sha1 is wrong.
struct Fake {
    url: String,
    asked: Mutex<Vec<String>>,
}

#[async_trait]
impl Provisioner for Fake {
    async fn plan(&self, ctx: &ProvisionContext<'_>) -> Result<Setup> {
        let version = ctx.env.version.clone().unwrap_or_default();
        self.asked.lock().unwrap().push(version.clone());
        assert_eq!(ctx.config["flavour"].as_str(), Some("plain"));
        let sha1 = match version.as_str() {
            "bad" => "0000000000000000000000000000000000000000".to_owned(),
            _ => sha1_hex(JAR),
        };
        let rel = |p: &str| RelPath::new(p).unwrap();
        Ok(Setup {
            id: format!("v{version}"),
            files: vec![
                RuntimeFile {
                    path: rel(&format!("versions/{version}.jar")),
                    url: format!("{}/game.jar", self.url),
                    size: Some(JAR.len() as u64),
                    sha1: Some(sha1),
                    unpack: None,
                    executable: false,
                },
                RuntimeFile {
                    path: rel("java/bin/java"),
                    url: format!("{}/java", self.url),
                    size: None,
                    sha1: None,
                    unpack: None,
                    executable: true,
                },
            ],
            steps: Vec::new(),
            launch: crate::provision::Launch::Java(JavaLaunch {
                java: Some(21),
                java_exe: Some(rel("java/bin/java")),
                main_class: "game.Main".to_owned(),
                classpath: vec![rel(&format!("versions/{version}.jar"))],
                jvm_args: vec![
                    "-Djava.library.path=${natives_directory}".to_owned(),
                    "-cp".to_owned(),
                    "${classpath}".to_owned(),
                ],
                game_args: vec![
                    "--username".to_owned(),
                    "${name}".to_owned(),
                    "--gameDir".to_owned(),
                    "${game_directory}".to_owned(),
                    "--version".to_owned(),
                    "${version_name}".to_owned(),
                    "${unknown}".to_owned(),
                ],
                vars: [("version_name".to_owned(), version)].into(),
                dirs: [("natives_directory".to_owned(), rel("natives"))].into(),
            }),
        })
    }
}

fn sha1_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha1::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

struct Player;

#[async_trait]
impl AccountKind for Player {
    fn title(&self) -> String {
        "Player".to_owned()
    }

    async fn start(&self) -> Result<SignIn> {
        unreachable!()
    }

    async fn finish(&self, _: &SignIn, _: &Cancel) -> Result<Account> {
        Ok(Account {
            id: "steve-id".to_owned(),
            kind: String::new(),
            name: "Steve".to_owned(),
            data: toml::Table::new(),
            secrets: BTreeMap::new(),
        })
    }

    async fn vars(&self, account: &mut Account) -> Result<BTreeMap<String, String>> {
        Ok([("name".to_owned(), account.name.clone())].into())
    }
}

struct Ext(String);

impl Extension for Ext {
    fn id(&self) -> &'static str {
        "blocks"
    }

    fn register(&self, ext: &mut Registrar<'_>) {
        ext.provisioner(
            "setup",
            Fake {
                url: self.0.clone(),
                asked: Mutex::default(),
            },
        );
        ext.account_kind("player", Player);
    }
}

fn game(instances: bool) -> GameDef {
    let mut def = new_game("blocks", "none");
    def.instances = Some(crate::game::InstancesDef { default: instances });
    def.env = toml::from_str("[version]\nname = \"Version\"").unwrap();
    let config: toml::Table = toml::from_str("[setup]\nflavour = \"plain\"").unwrap();
    def.ext.insert("blocks".to_owned(), config);
    def
}

fn sign_in() -> SignIn {
    SignIn::DeviceCode {
        url: String::new(),
        code: String::new(),
        url_with_code: None,
        expires: jiff::Timestamp::now(),
        interval: 5,
        state: String::new(),
    }
}

#[tokio::test]
async fn profiles_in_instances_are_set_up_and_started_with_java() {
    static FILES: &[(&str, &[u8])] = &[("/game.jar", JAR), ("/java", JAVA)];
    let url = serve(FILES);
    let tmp = tempfile::tempdir().unwrap();
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .deployer(NoDeployer)
        .extension(Ext(url))
        .open()
        .unwrap();
    pw.add_game(game(true)).unwrap();
    let profile = pw.create_profile("blocks", "a").unwrap();
    pw.set_env(&profile, "version", Some("1.0")).unwrap();
    assert!(pw.needs_provisioning(&profile).unwrap());
    let err = pw
        .plan_profile_launch(&profile, None, None)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("provision"), "{err}");

    let done = pw.provision(&profile).await.unwrap();
    assert_eq!(
        (done.setup.as_str(), done.files, done.downloaded),
        ("v1.0", 2, 2)
    );
    assert!(!pw.needs_provisioning(&profile).unwrap());
    let runtime = pw.paths().runtime("blocks.setup");
    assert_eq!(fs::read(runtime.join("versions/1.0.jar")).unwrap(), JAR);
    assert!(runtime.join("natives").is_dir());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(runtime.join("java/bin/java"))
            .unwrap()
            .permissions()
            .mode();
        assert_ne!(mode & 0o111, 0, "Java is runnable");
    }
    // what's there already isn't downloaded again
    assert_eq!(pw.provision(&profile).await.unwrap().downloaded, 0);

    // no account to play as yet
    let err = pw
        .plan_profile_launch(&profile, None, None)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("sign in"), "{err}");
    // which frontends offer to clear by signing in
    let blocker = err.blocker().expect("signing in is offered");
    assert_eq!(
        blocker.fix(),
        Some(&crate::fix::Fix::SignIn {
            ext: "blocks".to_owned(),
            game: "My Game".to_owned(),
        })
    );
    let groups = pw.account_groups().unwrap();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].ext, "blocks");
    assert_eq!(groups[0].kinds[0].id, "blocks.player");
    assert!(groups[0].accounts.is_empty());
    assert_eq!(groups[0].games, ["My Game"]);
    pw.finish_sign_in("blocks.player", &sign_in(), &Cancel::never())
        .await
        .unwrap();

    assert_eq!(pw.account_groups().unwrap()[0].accounts.len(), 1);
    // what Play shows it'll be signed in as
    let loaded = pw.load_profile(&profile).unwrap();
    let mine = pw.profile_accounts(&loaded).unwrap().expect("signs in");
    assert_eq!(mine.ext, "blocks");
    assert_eq!(mine.games, ["My Game"]);
    assert_eq!(mine.kinds.len(), 1);
    assert!(mine.accounts[0].default);

    let launch = pw.plan_profile_launch(&profile, None, None).await.unwrap();
    let java = runtime.join("java/bin/java");
    assert_eq!(launch.via, Via::Java { java: java.clone() });
    let instance = pw.instance_dir(&profile);
    assert_eq!(launch.cwd, instance);
    let at = |p: &Path| p.to_string_lossy().into_owned();
    // on NixOS, Java's run through steam-run
    let args = match launch.args.first() {
        Some(first) if *first == at(&java) => &launch.args[1..],
        _ => &launch.args[..],
    };
    assert_eq!(
        args,
        [
            "-Xmx4G".to_owned(),
            format!("-Djava.library.path={}", at(&runtime.join("natives"))),
            "-cp".to_owned(),
            at(&runtime.join("versions/1.0.jar")),
            "game.Main".to_owned(),
            "--username".to_owned(),
            "Steve".to_owned(),
            "--gameDir".to_owned(),
            at(&instance),
            "--version".to_owned(),
            "1.0".to_owned(),
            "${unknown}".to_owned(),
        ]
    );

    // the profile's own Java settings go over the runner's defaults, with
    // no game install to keep them in
    let runner = pw
        .profile_runner(&profile)
        .unwrap()
        .expect("started with Java");
    assert_eq!(runner.id, "java");
    let memory = runner
        .settings
        .iter()
        .find(|s| s.spec.key == "memory")
        .unwrap();
    assert_eq!(memory.default, Some(toml::Value::from("4G")));
    assert!(memory.value.is_none());
    pw.set_profile_runner_setting(&profile, "memory", Some("6G".into()))
        .unwrap();
    pw.set_profile_runner_setting(&profile, "args", Some("-XX:+UseZGC".into()))
        .unwrap();
    let err = pw
        .set_profile_runner_setting(&profile, "colour", Some("red".into()))
        .unwrap_err();
    assert!(err.to_string().contains("memory"), "{err}");
    let launch = pw.plan_profile_launch(&profile, None, None).await.unwrap();
    assert!(
        launch.args.contains(&"-Xmx6G".to_owned()),
        "{:?}",
        launch.args
    );
    assert!(!launch.args.contains(&"-Xmx4G".to_owned()));
    assert!(launch.args.contains(&"-XX:+UseZGC".to_owned()));
    let runner = pw.profile_runner(&profile).unwrap().unwrap();
    let memory = runner
        .settings
        .iter()
        .find(|s| s.spec.key == "memory")
        .unwrap();
    assert_eq!(memory.value, Some(toml::Value::from("6G")));
    pw.set_profile_runner_setting(&profile, "memory", None)
        .unwrap();
    let launch = pw.plan_profile_launch(&profile, None, None).await.unwrap();
    assert!(launch.args.contains(&"-Xmx4G".to_owned()));
    pw.set_profile_runner_setting(&profile, "args", None)
        .unwrap();
    assert!(runner.game.is_empty());

    // with the game set up, its own value is the default, and said to be
    // the game's
    let mut install = crate::GameInstall::new(tmp.path().to_owned());
    install.runners.insert(
        "java".to_owned(),
        toml::Table::from_iter([("memory".to_owned(), toml::Value::from("5G"))]),
    );
    pw.set_game_install("blocks", install).unwrap();
    let runner = pw.profile_runner(&profile).unwrap().unwrap();
    let memory = runner
        .settings
        .iter()
        .find(|s| s.spec.key == "memory")
        .unwrap();
    assert_eq!(memory.default, Some(toml::Value::from("5G")));
    assert_eq!(
        runner.game,
        toml::Table::from_iter([("memory".to_owned(), toml::Value::from("5G"))])
    );

    let err = pw
        .plan_profile_launch(&profile, None, Some("native"))
        .await
        .unwrap_err();
    assert!(err.to_string().contains("can't be run with"), "{err}");

    // picking another version means setting it up again, and a file
    // that isn't what it should be isn't kept
    pw.set_env(&profile, "version", Some("bad")).unwrap();
    assert!(pw.needs_provisioning(&profile).unwrap());
    let err = pw.provision(&profile).await.unwrap_err();
    assert!(err.to_string().contains("not the file expected"), "{err}");
    assert!(!runtime.join("versions/bad.jar").exists());
    assert!(pw.needs_provisioning(&profile).unwrap());
}

#[tokio::test]
async fn only_profiles_in_instances_are_set_up() {
    let tmp = tempfile::tempdir().unwrap();
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .deployer(NoDeployer)
        .extension(Ext(String::new()))
        .open()
        .unwrap();
    pw.add_game(game(false)).unwrap();
    let profile = pw.create_profile("blocks", "a").unwrap();
    assert!(!pw.needs_provisioning(&profile).unwrap());
    // not started by patchwork, so not signed in to anything
    let loaded = pw.load_profile(&profile).unwrap();
    assert!(pw.profile_accounts(&loaded).unwrap().is_none());
    let err = pw.provision(&profile).await.unwrap_err();
    assert!(err.to_string().contains("instance on"), "{err}");
    // the game's runner settings are all it has
    assert!(pw.profile_runner(&profile).unwrap().is_none());
    let err = pw
        .set_profile_runner_setting(&profile, "memory", Some("4G".into()))
        .unwrap_err();
    assert!(err.to_string().contains("game's"), "{err}");

    // without the extension on, there's nothing to set it up
    let mut plain = game(true);
    plain.id = "plain".to_owned();
    plain.ext.clear();
    pw.add_game(plain).unwrap();
    let profile = pw.create_profile("plain", "b").unwrap();
    assert!(!pw.needs_provisioning(&profile).unwrap());
    let loaded = pw.load_profile(&profile).unwrap();
    assert!(pw.profile_accounts(&loaded).unwrap().is_none());
    let options = pw.profile_launch_options(&loaded).unwrap().unwrap();
    assert!(options[0].unavailable.is_some());
    let err = pw
        .plan_profile_launch(&profile, None, None)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("can't start"), "{err}");
}

/// Sets the game up as the version picked, with the `build` it picks or
/// else the newest, which the test moves on; a new profile starts on
/// version 2.0.
struct Builds(std::sync::Arc<Mutex<String>>);

#[async_trait]
impl Provisioner for Builds {
    async fn plan(&self, ctx: &ProvisionContext<'_>) -> Result<Setup> {
        let version = ctx.env.version.clone().unwrap();
        // what's left to Auto comes in worked out, so it's what's recorded
        let build = ctx.env.axes["build"].clone();
        Ok(Setup {
            id: format!("v{version}-{build}"),
            files: Vec::new(),
            steps: Vec::new(),
            launch: crate::provision::Launch::Java(JavaLaunch {
                java: Some(21),
                java_exe: None,
                main_class: "game.Main".to_owned(),
                classpath: Vec::new(),
                jvm_args: Vec::new(),
                game_args: Vec::new(),
                vars: BTreeMap::new(),
                dirs: BTreeMap::new(),
            }),
        })
    }

    async fn default_value(
        &self,
        ctx: &ProvisionContext<'_>,
        axis: &str,
    ) -> Result<Option<String>> {
        Ok((axis == "build" && ctx.env.version.is_some()).then(|| self.0.lock().unwrap().clone()))
    }

    async fn initial_value(&self, _: &ProvisionContext<'_>, axis: &str) -> Result<Option<String>> {
        Ok((axis == EnvDefs::VERSION).then(|| "2.0".to_owned()))
    }

    async fn env_values(
        &self,
        _: &ProvisionContext<'_>,
        axis: &str,
    ) -> Result<Option<Vec<EnvValue>>> {
        Ok((axis == EnvDefs::VERSION).then(|| {
            vec![
                EnvValue::new("2.1").note("beta"),
                EnvValue::new("2.0").note("latest"),
                EnvValue::new("1.0"),
            ]
        }))
    }
}

struct BuildsExt(std::sync::Arc<Mutex<String>>);

impl Extension for BuildsExt {
    fn id(&self) -> &'static str {
        "builds"
    }

    fn register(&self, ext: &mut Registrar<'_>) {
        ext.provisioner("setup", Builds(self.0.clone()));
    }
}

fn builds_game() -> GameDef {
    let mut def = new_game("builds", "none");
    def.instances = Some(crate::game::InstancesDef { default: true });
    def.env = toml::from_str(
        "[version]\nname = \"Version\"\n[build]\nname = \"Build\"\nwith = \"version\"\ndepends = [\"version\"]",
    )
    .unwrap();
    def.ext.insert("builds".to_owned(), toml::Table::new());
    def
}

#[tokio::test]
async fn what_auto_is_set_up_with_is_shown_and_follows_the_newest() {
    let newest = std::sync::Arc::new(Mutex::new("b1".to_owned()));
    let tmp = tempfile::tempdir().unwrap();
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .deployer(NoDeployer)
        .extension(BuildsExt(newest.clone()))
        .open()
        .unwrap();
    pw.add_game(builds_game()).unwrap();
    let profile = pw.create_profile("builds", "a").unwrap();

    // the version can't be left to Auto: setting up asks for one
    let err = pw.provision(&profile).await.unwrap_err();
    assert_eq!(err.fix(), Some(Fix::ProfileSettings), "{err}");
    // and a new profile starts with the one the provisioner suggests
    pw.start_env(&profile).await.unwrap();
    let loaded = pw.load_profile(&profile).unwrap();
    assert_eq!(loaded.env.get("version").map(String::as_str), Some("2.0"));
    assert!(!loaded.env.contains_key("build"), "build stays on Auto");

    // nothing's set up yet: only the pick is known, and Auto's looked up
    let current = pw.env_current(&loaded).unwrap();
    assert_eq!(
        current,
        BTreeMap::from([("version".to_owned(), "2.0".to_owned())])
    );
    let auto = pw.env_auto(&profile).await.unwrap();
    assert_eq!(
        auto,
        BTreeMap::from([("build".to_owned(), "b1".to_owned())])
    );

    let done = pw.provision(&profile).await.unwrap();
    assert_eq!(done.setup, "v2.0-b1");
    assert!(done.moved.is_empty());
    let current = pw.env_current(&loaded).unwrap();
    assert_eq!(current.get("build").map(String::as_str), Some("b1"));
    assert!(!pw.provision_due(&profile).await.unwrap());

    // a newer build is out: starting it sets it up again, and says so
    *newest.lock().unwrap() = "b2".to_owned();
    assert!(pw.provision_due(&profile).await.unwrap());
    assert_eq!(
        pw.env_current(&loaded)
            .unwrap()
            .get("build")
            .map(String::as_str),
        Some("b1"),
        "what's set up is what it's on until then"
    );
    let done = pw.provision(&profile).await.unwrap();
    assert_eq!(done.setup, "v2.0-b2");
    assert_eq!(
        done.moved,
        vec![EnvMove {
            axis: "build".to_owned(),
            name: "Build".to_owned(),
            from: "b1".to_owned(),
            to: "b2".to_owned(),
        }]
    );
    assert!(!pw.provision_due(&profile).await.unwrap());

    // picking another version isn't Auto moving on
    pw.set_env(&profile, "version", Some("3.0")).unwrap();
    *newest.lock().unwrap() = "b3".to_owned();
    assert!(pw.provision(&profile).await.unwrap().moved.is_empty());

    // a picked build stays put however new the newest is
    pw.set_env(&profile, "build", Some("b2")).unwrap();
    pw.provision(&profile).await.unwrap();
    *newest.lock().unwrap() = "b4".to_owned();
    assert!(!pw.provision_due(&profile).await.unwrap());
    let loaded = pw.load_profile(&profile).unwrap();
    assert_eq!(
        pw.env_current(&loaded)
            .unwrap()
            .get("build")
            .map(String::as_str),
        Some("b2")
    );
}

#[tokio::test]
async fn new_profiles_are_asked_for_what_they_run_on() {
    let tmp = tempfile::tempdir().unwrap();
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .deployer(NoDeployer)
        .extension(BuildsExt(std::sync::Arc::new(Mutex::new("b1".to_owned()))))
        .open()
        .unwrap();
    let mut def = builds_game();
    // a choice with a default to start on is asked for; one without isn't
    def.env = toml::from_str(
        "[version]\nname = \"Version\"\n\
         [build]\nname = \"Build\"\nwith = \"version\"\ndepends = [\"version\"]\n\
         [flavour]\nname = \"Flavour\"\nchoices = [\"plain\", \"spicy\"]\ndefault = \"plain\"\n\
         [platform]\nname = \"Platform\"\nchoices = [\"a\", \"b\"]",
    )
    .unwrap();
    pw.add_game(def).unwrap();

    let axes = pw.new_profile_axes("builds").unwrap();
    let ids: Vec<&str> = axes.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(
        ids,
        ["flavour", "version"],
        "not build, which goes with version"
    );
    assert_eq!(axes[0].default.as_deref(), Some("plain"));

    let found = pw
        .new_profile_values("builds", &BTreeMap::new(), "version")
        .await
        .unwrap();
    assert_eq!(found.initial.as_deref(), Some("2.0"));
    assert_eq!(found.values.unwrap().len(), 3);

    // what's picked is kept, spelled as the axis spells it
    let picks = BTreeMap::from([
        ("version".to_owned(), "1.0".to_owned()),
        ("flavour".to_owned(), "Spicy".to_owned()),
    ]);
    let profile = pw.create_profile_with("builds", "a", &picks).unwrap();
    pw.start_env(&profile).await.unwrap();
    let loaded = pw.load_profile(&profile).unwrap();
    assert_eq!(
        loaded.env["version"], "1.0",
        "start_env leaves a pick alone"
    );
    assert_eq!(loaded.env["flavour"], "spicy");

    // and what can't be picked isn't made at all
    let bad = BTreeMap::from([("flavour".to_owned(), "sweet".to_owned())]);
    assert!(pw.create_profile_with("builds", "b", &bad).is_err());
    let unknown = BTreeMap::from([("colour".to_owned(), "red".to_owned())]);
    assert!(pw.create_profile_with("builds", "b", &unknown).is_err());
    assert_eq!(pw.profiles().unwrap().len(), 1);

    // a game patchwork doesn't set up is asked for nothing it'd look up
    let mut plain = new_game("plain", "none");
    plain.env = toml::from_str("[version]\nname = \"Version\"").unwrap();
    pw.add_game(plain).unwrap();
    assert!(pw.new_profile_axes("plain").unwrap().is_empty());
}
