use super::*;
use patchwork_core::provision::JavaLaunch;

fn values(values: &[EnvValue]) -> Vec<(String, Option<String>)> {
    values
        .iter()
        .map(|v| (v.value.clone(), v.note.clone()))
        .collect()
}

#[test]
fn neoforge_versions_follow_minecraft_versions() {
    assert_eq!(neoforge_prefix("1.21.1").as_deref(), Some("21.1."));
    assert_eq!(neoforge_prefix("1.21").as_deref(), Some("21.0."));
    assert_eq!(neoforge_prefix("1.20.4").as_deref(), Some("20.4."));
    assert_eq!(neoforge_prefix("26.1").as_deref(), Some("26.1.0."));
    assert_eq!(neoforge_prefix("26.1.2").as_deref(), Some("26.1.2."));
    assert_eq!(neoforge_prefix("25w14craftmine"), None);
    assert_eq!(neoforge_prefix("1.21.1.1"), None);

    let all: Vec<String> = [
        "21.0.167",
        "21.1.0-beta",
        "21.1.1",
        "21.1.2",
        "21.1.3-beta",
        "21.10.1",
        "26.1.0.19-beta",
    ]
    .map(String::from)
    .into();
    let some = |v: &str, n: Option<&str>| (v.to_owned(), n.map(str::to_owned));
    assert_eq!(
        values(&neoforge_values("1.21.1", &all)),
        [
            some("21.1.3-beta", Some("beta")),
            some("21.1.2", Some("newest stable")),
            some("21.1.1", None),
            some("21.1.0-beta", Some("beta")),
        ]
    );
    assert_eq!(
        values(&neoforge_values("26.1", &all)),
        [some("26.1.0.19-beta", Some("beta"))]
    );
}

#[test]
fn forge_versions_drop_the_minecraft_version() {
    let all = BTreeMap::from([(
        "1.21.1".to_owned(),
        ["1.21.1-52.0.0", "1.21.1-52.1.20", "1.21.1-52.1.21"]
            .map(String::from)
            .into(),
    )]);
    let promos = BTreeMap::from([
        ("1.21.1-recommended".to_owned(), "52.1.20".to_owned()),
        ("1.21.1-latest".to_owned(), "52.1.21".to_owned()),
    ]);
    let some = |v: &str, n: Option<&str>| (v.to_owned(), n.map(str::to_owned));
    assert_eq!(
        values(&forge_values("1.21.1", &all, &promos)),
        [
            some("52.1.21", Some("latest")),
            some("52.1.20", Some("recommended")),
            some("52.0.0", None),
        ]
    );
    assert!(forge_values("1.20.1", &all, &promos).is_empty());
}

#[test]
fn fills_in_keys_it_knows() {
    let data = BTreeMap::from([
        ("ROOT".to_owned(), "${runtime}".to_owned()),
        ("SIDE".to_owned(), "client".to_owned()),
    ]);
    assert_eq!(fill("{ROOT}/run.sh", &data), "${runtime}/run.sh");
    assert_eq!(fill("--side={SIDE}", &data), "--side=client");
    assert_eq!(fill("{NOPE} {", &data), "{NOPE} {");
}

fn library(name: &str, url: &str, path: &str) -> Library {
    serde_json::from_value(serde_json::json!({
        "name": name,
        "downloads": {"artifact": {"path": path, "url": url, "size": 1}},
    }))
    .unwrap()
}

/// An installer like Forge's for 1.20.1: a processor for the server
/// only, one for the client whose output has a sha1, data of each kind,
/// a library it brings in `maven/` and one its processors make.
fn installer() -> Installer {
    let profile = serde_json::json!({
        "minecraft": "1.20.1",
        "json": "/version.json",
        "path": "net.minecraftforge:forge:1.20.1-47.4.29:shim",
        "data": {
            "BINPATCH": {"client": "/data/client.lzma", "server": "/data/server.lzma"},
            "MC_SLIM": {"client": "[net.minecraft:client:1.20.1:slim]", "server": "x"},
            "MC_SLIM_SHA": {"client": "'abc123'", "server": "'def'"},
            "PATCHED": {"client": "[net.minecraftforge:forge:1.20.1-47.4.29:client]", "server": "x"},
        },
        "processors": [
            {"sides": ["server"], "jar": "net.minecraftforge:installertools:1.4.1", "args": ["--task", "BUNDLER_EXTRACT"]},
            {
                "jar": "net.minecraftforge:jarsplitter:1.1.4",
                "classpath": ["net.sf.jopt-simple:jopt-simple:5.0.4"],
                "args": ["--input", "{MINECRAFT_JAR}", "--slim", "{MC_SLIM}", "--patch", "{BINPATCH}", "--mcp", "[de.oceanlabs.mcp:mcp_config:1.20.1@zip]"],
                "outputs": {"{MC_SLIM}": "{MC_SLIM_SHA}"},
            },
        ],
    });
    let mut profile: InstallProfile = serde_json::from_value(profile).unwrap();
    profile.libraries = vec![library(
        "net.minecraftforge:jarsplitter:1.1.4",
        "https://maven.minecraftforge.net/net/minecraftforge/jarsplitter/1.1.4/jarsplitter-1.1.4.jar",
        "net/minecraftforge/jarsplitter/1.1.4/jarsplitter-1.1.4.jar",
    )];
    Installer {
        kind: Kind::Forge,
        version: "47.4.29".to_owned(),
        url: "https://maven.minecraftforge.net/net/minecraftforge/forge/1.20.1-47.4.29/forge-1.20.1-47.4.29-installer.jar".to_owned(),
        size: 10,
        profile,
        json: serde_json::from_value(serde_json::json!({"id": "1.20.1-forge-47.4.29"})).unwrap(),
        maven: HashSet::from([
            "net/minecraftforge/fmlcore/1.20.1-47.4.29/fmlcore-1.20.1-47.4.29.jar".to_owned(),
            "net/minecraftforge/forge/1.20.1-47.4.29/forge-1.20.1-47.4.29-shim.jar".to_owned(),
        ]),
    }
}

fn file(path: &str, url: &str) -> RuntimeFile {
    RuntimeFile {
        path: RelPath::new(path).unwrap(),
        url: url.to_owned(),
        size: None,
        sha1: None,
        unpack: None,
        executable: false,
    }
}

#[test]
fn does_what_the_installer_does_for_the_client() {
    let id = "1.20.1-forge-47.4.29";
    let mut setup = Setup {
        id: id.to_owned(),
        files: vec![
            file(
                "libraries/net/minecraftforge/fmlcore/1.20.1-47.4.29/fmlcore-1.20.1-47.4.29.jar",
                "",
            ),
            file(
                "libraries/net/minecraftforge/forge/1.20.1-47.4.29/forge-1.20.1-47.4.29-client.jar",
                "",
            ),
            file(
                "libraries/org/ow2/asm/asm/9.5/asm-9.5.jar",
                "https://libraries.minecraft.net/asm.jar",
            ),
        ],
        steps: Vec::new(),
        launch: Launch::Java(JavaLaunch {
            java: Some(17),
            java_exe: None,
            main_class: "Main".to_owned(),
            classpath: Vec::new(),
            jvm_args: Vec::new(),
            game_args: Vec::new(),
            vars: BTreeMap::new(),
            dirs: BTreeMap::new(),
        }),
    };
    let jar = RelPath::new(&format!("versions/{id}/{id}.jar")).unwrap();
    add(&mut setup, &installer(), &jar).unwrap();

    let installer_path = format!("installers/{id}/forge-1.20.1-47.4.29-installer.jar");
    let paths: Vec<&str> = setup.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(
        paths,
        [
            "libraries/org/ow2/asm/asm/9.5/asm-9.5.jar",
            installer_path.as_str(),
            "libraries/net/minecraftforge/jarsplitter/1.1.4/jarsplitter-1.1.4.jar",
        ],
        "files without a URL aren't downloaded; the processors' libraries are"
    );

    let extract = |entry: &str, to: &str| Step::Extract {
        from: RelPath::new(&installer_path).unwrap(),
        entry: entry.to_owned(),
        to: RelPath::new(to).unwrap(),
    };
    let fmlcore = "net/minecraftforge/fmlcore/1.20.1-47.4.29/fmlcore-1.20.1-47.4.29.jar";
    let shim = "net/minecraftforge/forge/1.20.1-47.4.29/forge-1.20.1-47.4.29-shim.jar";
    let patched =
        "libraries/net/minecraftforge/forge/1.20.1-47.4.29/forge-1.20.1-47.4.29-client.jar";
    let slim = "libraries/net/minecraft/client/1.20.1/client-1.20.1-slim.jar";
    assert_eq!(
        setup.steps,
        [
            extract(&format!("maven/{fmlcore}"), &format!("libraries/{fmlcore}")),
            extract(&format!("maven/{shim}"), &format!("libraries/{shim}")),
            extract(
                "data/client.lzma",
                &format!("installers/{id}/data/client.lzma")
            ),
            Step::Java(JavaStep {
                name: "Forge 47.4.29".to_owned(),
                java: Some(17),
                java_exe: None,
                jar: RelPath::new(
                    "libraries/net/minecraftforge/jarsplitter/1.1.4/jarsplitter-1.1.4.jar"
                )
                .unwrap(),
                classpath: vec![
                    RelPath::new(
                        "libraries/net/sf/jopt-simple/jopt-simple/5.0.4/jopt-simple-5.0.4.jar"
                    )
                    .unwrap()
                ],
                args: [
                    "--input".to_owned(),
                    format!("${{runtime}}/versions/{id}/{id}.jar"),
                    "--slim".to_owned(),
                    format!("${{runtime}}/{slim}"),
                    "--patch".to_owned(),
                    format!("${{runtime}}/installers/{id}/data/client.lzma"),
                    "--mcp".to_owned(),
                    "${runtime}/libraries/de/oceanlabs/mcp/mcp_config/1.20.1/mcp_config-1.20.1.zip"
                        .to_owned(),
                ]
                .into(),
                outputs: BTreeMap::from([
                    (RelPath::new(slim).unwrap(), Some("abc123".to_owned())),
                    // made by a processor, and PATCHED
                    (RelPath::new(patched).unwrap(), None),
                ]),
            }),
        ]
    );
}

#[test]
fn without_processors_a_library_nowhere_is_an_error() {
    let mut installer = installer();
    installer.profile.processors.clear();
    let mut setup = Setup {
        id: "x".to_owned(),
        files: vec![file("libraries/a/b/1/b-1.jar", "")],
        steps: Vec::new(),
        launch: Launch::Java(JavaLaunch {
            java: None,
            java_exe: None,
            main_class: "Main".to_owned(),
            classpath: Vec::new(),
            jvm_args: Vec::new(),
            game_args: Vec::new(),
            vars: BTreeMap::new(),
            dirs: BTreeMap::new(),
        }),
    };
    let jar = RelPath::new("versions/x/x.jar").unwrap();
    let err = add(&mut setup, &installer, &jar).unwrap_err();
    assert!(err.to_string().contains("libraries/a/b/1/b-1.jar"), "{err}");
}
