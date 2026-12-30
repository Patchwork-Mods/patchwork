use std::fs;
use std::io::Write;
use std::sync::{Arc, Mutex};

use patchwork_core::event::Event;
use patchwork_core::source::{ResolvedMod, Source, SourceContext};
use zip::write::SimpleFileOptions;

use super::*;

fn minecraft() -> GameDef {
    toml::from_str(
        r#"
        schema = 1
        id = "minecraft"
        name = "Minecraft"
        [env.version]
        name = "Minecraft version"
        [env.loader]
        name = "Mod loader"
        choices = ["fabric", "neoforge", "vanilla"]
        default = "fabric"
        [env.loader-version]
        name = "Mod loader version"
        [sources.modrinth]
        [kinds.mod]
        name = "Mod"
        [deployer]
        kind = "rules"
        "#,
    )
    .unwrap()
}

/// Takes Modrinth's CDN links, and names projects `Name of <id>`.
struct FakeModrinth;

#[async_trait]
impl Source for FakeModrinth {
    fn id(&self) -> &str {
        MODRINTH
    }

    async fn resolve(
        &self,
        _: &SourceContext<'_>,
        _: &str,
        _: Option<&str>,
    ) -> Result<ResolvedMod> {
        unreachable!("imports don't resolve")
    }

    fn parse_url(&self, _: &SourceContext<'_>, url: &str) -> Result<Option<ModSpec>> {
        let Some(rest) = url.strip_prefix("https://cdn.modrinth.com/data/") else {
            return Ok(None);
        };
        let parts: Vec<&str> = rest.split('/').collect();
        Ok(Some(ModSpec {
            source: MODRINTH.to_owned(),
            id: parts[0].to_owned(),
            version: Some(parts[2].to_owned()),
        }))
    }

    async fn summary(
        &self,
        _: &SourceContext<'_>,
        id: &str,
    ) -> Result<Option<patchwork_core::search::ModSummary>> {
        Ok(Some(patchwork_core::search::ModSummary {
            source: MODRINTH.to_owned(),
            id: id.to_owned(),
            name: format!("Name of {id}"),
            file: None,
            url: None,
            author: None,
            author_url: None,
            summary: None,
            icon_url: None,
            downloads: None,
            rating: None,
            updated: None,
            latest_version: None,
            categories: Vec::new(),
        }))
    }
}

/// Names projects `Project <id>` and words file ids as `File <id>`.
struct FakeCurseForge;

#[async_trait]
impl Source for FakeCurseForge {
    fn id(&self) -> &str {
        CURSEFORGE
    }

    async fn resolve(
        &self,
        _: &SourceContext<'_>,
        _: &str,
        _: Option<&str>,
    ) -> Result<ResolvedMod> {
        unreachable!("imports don't resolve")
    }

    async fn version_number(
        &self,
        _: &SourceContext<'_>,
        _: &str,
        version: &str,
    ) -> Result<Option<String>> {
        Ok(Some(format!("File {version}")))
    }

    async fn summary(
        &self,
        _: &SourceContext<'_>,
        id: &str,
    ) -> Result<Option<patchwork_core::search::ModSummary>> {
        Ok(Some(patchwork_core::search::ModSummary {
            source: CURSEFORGE.to_owned(),
            id: id.to_owned(),
            name: format!("Project {id}"),
            file: None,
            url: None,
            author: None,
            author_url: None,
            summary: None,
            icon_url: None,
            downloads: None,
            rating: None,
            updated: None,
            latest_version: None,
            categories: Vec::new(),
        }))
    }
}

#[derive(Default)]
struct Warnings(Mutex<Vec<String>>);

impl patchwork_core::event::Reporter for Warnings {
    fn report(&self, event: Event) {
        if let Event::Warning(w) = event {
            self.0.lock().unwrap().push(w);
        }
    }
}

fn zip_of(files: &[(&str, &str)]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, text) in files {
        zip.start_file(*name, SimpleFileOptions::default()).unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

const MMC_PACK: &str = r#"{
  "components": [
    { "uid": "org.lwjgl3", "version": "3.3.3", "dependencyOnly": true },
    { "uid": "net.minecraft", "version": "1.21.1", "important": true },
    { "uid": "net.neoforged", "version": "21.1.268" }
  ],
  "formatVersion": 1
}"#;

const SODIUM: &str = r#"
filename = 'sodium-neoforge-0.8.13+mc1.21.1.jar'
name = 'Sodium'
side = 'client'

[download]
hash = 'abc'
hash-format = 'sha512'
mode = 'url'
url = 'https://cdn.modrinth.com/data/AANobbMI/versions/u1OEbNKx/sodium-neoforge-0.8.13+mc1.21.1.jar'

[update.modrinth]
mod-id = 'AANobbMI'
version = 'u1OEbNKx'
"#;

const OFF: &str = r#"
filename = 'off.jar'
name = 'Off'

[download]
url = 'https://cdn.modrinth.com/data/OFFOFFOF/versions/v1/off.jar'
"#;

const CF_ONLY: &str = r#"
filename = 'cf-only.jar'
name = 'CF Only'

[download]
hash-format = 'sha1'
hash = 'abc'
mode = 'metadata:curseforge'
url = ''

[update.curseforge]
file-id = 1
project-id = 2
"#;

const CURSEFORGE_GONE: &str = r#"
filename = 'gone.jar'
name = 'Gone'

[download]
mode = 'metadata:curseforge'
"#;

/// An instance in a folder, with mods from Modrinth and CurseForge.
fn sky_pack() -> Vec<u8> {
    zip_of(&[
        ("Sky Pack/", ""),
        (
            "Sky Pack/instance.cfg",
            "[General]\nConfigVersion=1.2\nname=Sky Pack 2.0\n",
        ),
        ("Sky Pack/mmc-pack.json", MMC_PACK),
        ("Sky Pack/minecraft/mods/.index/sodium.pw.toml", SODIUM),
        ("Sky Pack/minecraft/mods/.index/off.pw.toml", OFF),
        ("Sky Pack/minecraft/mods/.index/cf-only.pw.toml", CF_ONLY),
        (
            "Sky Pack/minecraft/mods/.index/gone.pw.toml",
            CURSEFORGE_GONE,
        ),
        (
            "Sky Pack/minecraft/mods/sodium-neoforge-0.8.13+mc1.21.1.jar",
            "sodium",
        ),
        ("Sky Pack/minecraft/mods/off.jar.disabled", "off"),
        ("Sky Pack/minecraft/mods/cf-only.jar", "cf"),
        ("Sky Pack/minecraft/mods/Mine.jar.disabled", "mine"),
        ("Sky Pack/minecraft/config/sodium.json", "settings"),
        ("Sky Pack/minecraft/options.txt", "options"),
        ("Sky Pack/minecraft/logs/latest.log", "log"),
        ("Sky Pack/minecraft/.mixin.out/class/A.class", "a"),
    ])
}

#[tokio::test]
async fn imports_an_instance_in_a_folder() {
    let game = minecraft();
    let mut sources: BTreeMap<String, Arc<dyn Source>> = BTreeMap::new();
    sources.insert(MODRINTH.to_owned(), Arc::new(FakeModrinth));
    let scratch = tempfile::tempdir().unwrap();
    let warnings = Warnings::default();
    let ctx = FormatContext {
        game: Some(&game),
        sources: &sources,
        settings: Default::default(),
        links: Default::default(),
        reporter: &warnings,
        scratch: scratch.path(),
        env: None,
    };
    let input = sky_pack();
    assert!(Prism.detect(&input));
    assert!(!crate::Mrpack.detect(&input));

    let shared = Prism.import(&ctx, &input).await.unwrap();
    assert_eq!(shared.name.as_deref(), Some("Sky Pack 2.0"));
    assert_eq!(Prism.name(&input).as_deref(), Some("Sky Pack 2.0"));
    let env = shared.env.unwrap();
    assert_eq!(env["version"], "1.21.1");
    assert_eq!(env["loader"], "neoforge");
    assert_eq!(env["loader-version"], "21.1.268");

    let mods: Vec<_> = shared
        .mods
        .iter()
        .map(|m| {
            (
                m.name.as_str(),
                m.source.as_str(),
                m.kind.as_deref(),
                m.enabled,
            )
        })
        .collect();
    assert_eq!(
        mods,
        [
            ("Name of OFFOFFOF", "modrinth", None, false),
            ("Name of AANobbMI", "modrinth", None, true),
            ("Mine", "local", Some("mod"), false),
            // without the CurseForge source, its file as it is
            ("CF Only", "local", Some("mod"), true),
        ]
    );
    assert_eq!(shared.mods[1].version.as_deref(), Some("u1OEbNKx"));

    let local = |name: &str| {
        let m = shared.mods.iter().find(|m| m.name == name).unwrap();
        let hash: patchwork_core::hash::ContentHash = m.id.parse().unwrap();
        &shared.bundled[&hash]
    };
    assert_eq!(local("Mine").name, "Mine.jar");
    assert_eq!(fs::read_to_string(&local("Mine").path).unwrap(), "mine");
    let files = &shared.starting_files.as_ref().unwrap().path;
    let mut found: Vec<String> = walkdir::WalkDir::new(files)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file())
        .map(|e| {
            e.path()
                .strip_prefix(files)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/")
        })
        .collect();
    found.sort();
    assert_eq!(found, ["config/sodium.json", "options.txt"]);

    let warnings = warnings.0.into_inner().unwrap();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("Gone"), "{warnings:?}");
}

#[tokio::test]
async fn curseforge_mods_come_from_curseforge() {
    let game = minecraft();
    let mut sources: BTreeMap<String, Arc<dyn Source>> = BTreeMap::new();
    sources.insert(MODRINTH.to_owned(), Arc::new(FakeModrinth));
    sources.insert(CURSEFORGE.to_owned(), Arc::new(FakeCurseForge));
    let scratch = tempfile::tempdir().unwrap();
    let warnings = Warnings::default();
    let ctx = FormatContext {
        game: Some(&game),
        sources: &sources,
        settings: Default::default(),
        links: Default::default(),
        reporter: &warnings,
        scratch: scratch.path(),
        env: None,
    };
    let shared = Prism.import(&ctx, &sky_pack()).await.unwrap();
    let mods: Vec<_> = shared
        .mods
        .iter()
        .map(|m| {
            (
                m.name.as_str(),
                m.source.as_str(),
                m.id.as_str(),
                m.version.as_deref(),
                m.enabled,
            )
        })
        .collect();
    assert_eq!(
        mods,
        [
            ("Project 2", "curseforge", "2", Some("File 1"), true),
            (
                "Name of OFFOFFOF",
                "modrinth",
                "OFFOFFOF",
                Some("v1"),
                false
            ),
            (
                "Name of AANobbMI",
                "modrinth",
                "AANobbMI",
                Some("u1OEbNKx"),
                true
            ),
            ("Mine", "local", shared.mods[3].id.as_str(), None, false),
        ]
    );
    // its file isn't bundled as well
    assert_eq!(shared.bundled.len(), 1);
    // one without CurseForge's ids is still left out
    let warnings = warnings.0.into_inner().unwrap();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("Gone"), "{warnings:?}");
}

#[tokio::test]
async fn an_instance_at_the_top_with_no_loader() {
    let game = minecraft();
    let sources = BTreeMap::new();
    let scratch = tempfile::tempdir().unwrap();
    let ctx = FormatContext {
        game: Some(&game),
        sources: &sources,
        settings: Default::default(),
        links: Default::default(),
        reporter: &patchwork_core::event::Silent,
        scratch: scratch.path(),
        env: None,
    };
    let input = zip_of(&[
        (
            "mmc-pack.json",
            r#"{"components": [{"uid": "net.minecraft", "cachedVersion": "1.20.1"}]}"#,
        ),
        (".minecraft/options.txt", "options"),
    ]);
    assert!(Prism.detect(&input));
    let shared = Prism.import(&ctx, &input).await.unwrap();
    assert_eq!(shared.name.as_deref(), Some("Prism instance"));
    // the window falls back to the file's name instead
    assert_eq!(Prism.name(&input), None);
    let env = shared.env.unwrap();
    assert_eq!(env["version"], "1.20.1");
    assert_eq!(env["loader"], "vanilla");
    assert!(shared.mods.is_empty());
    let files = shared.starting_files.unwrap().path;
    assert_eq!(
        fs::read_to_string(files.join("options.txt")).unwrap(),
        "options"
    );
}

#[test]
fn only_instances_are_detected() {
    // deeper than one folder in
    let input = zip_of(&[("a/b/mmc-pack.json", "{}")]);
    assert!(!Prism.detect(&input));
    assert!(!Prism.detect(b"not a zip"));
    let input = zip_of(&[("not-mmc-pack.json", "{}")]);
    assert!(!Prism.detect(&input));
}

#[test]
fn reads_the_name_from_instance_cfg() {
    assert_eq!(
        instance_name("[General]\niconKey=default\nname=Aeronautics 2.0\nnotes=\n").as_deref(),
        Some("Aeronautics 2.0")
    );
    assert_eq!(instance_name("[General]\nname=\n"), None);
}
