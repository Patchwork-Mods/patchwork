use std::io::Write;
use std::sync::{Arc, Mutex};

use patchwork_core::search::ModSummary;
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
        choices = ["fabric", "quilt", "forge", "neoforge", "vanilla"]
        default = "fabric"
        [env.loader-version]
        name = "Mod loader version"
        [sources.curseforge]
        game = 432
        classes = { mod = 6 }
        [deployer]
        kind = "rules"
        "#,
    )
    .unwrap()
}

/// Names project `n` `Mod n` and file `f` `File f`, all at once, and
/// remembers how many times it was asked.
#[derive(Default)]
struct FakeCurseForge {
    batches: Mutex<usize>,
}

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

    async fn summary(&self, _: &SourceContext<'_>, _: &str) -> Result<Option<ModSummary>> {
        unreachable!("asked all at once")
    }

    async fn summaries(
        &self,
        _: &SourceContext<'_>,
        ids: &[String],
    ) -> Result<Vec<Option<ModSummary>>> {
        *self.batches.lock().unwrap() += 1;
        Ok(ids
            .iter()
            .map(|id| {
                Some(ModSummary {
                    source: CURSEFORGE.to_owned(),
                    id: id.clone(),
                    name: format!("Mod {id}"),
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
                })
            })
            .collect())
    }

    async fn version_numbers(
        &self,
        _: &SourceContext<'_>,
        pins: &[(String, String)],
    ) -> Result<Vec<Option<String>>> {
        *self.batches.lock().unwrap() += 1;
        Ok(pins
            .iter()
            .map(|(_, v)| Some(format!("File {v}")))
            .collect())
    }
}

#[derive(Default)]
struct Silent;

impl patchwork_core::event::Reporter for Silent {
    fn report(&self, _: patchwork_core::event::Event) {}
}

fn pack(manifest: &str, extra: &[&str]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    zip.start_file(MANIFEST, SimpleFileOptions::default())
        .unwrap();
    zip.write_all(manifest.as_bytes()).unwrap();
    for name in extra {
        zip.start_file(*name, SimpleFileOptions::default()).unwrap();
        zip.write_all(b"x").unwrap();
    }
    zip.finish().unwrap().into_inner()
}

const MANIFEST_JSON: &str = r#"{
  "minecraft": {
    "version": "1.21.1",
    "modLoaders": [{ "id": "neoforge-21.1.172", "primary": true }]
  },
  "manifestType": "minecraftModpack",
  "manifestVersion": 1,
  "name": "Sky Pack",
  "version": "1.0",
  "author": "someone",
  "files": [
    { "projectID": 238222, "fileID": 5101366, "required": true },
    { "projectID": 306612, "fileID": 5200000, "required": false },
    { "projectID": 238222, "fileID": 5101366, "required": true }
  ],
  "overrides": "overrides"
}"#;

#[tokio::test]
async fn imports_a_modpack() {
    let game = minecraft();
    let source = Arc::new(FakeCurseForge::default());
    let mut sources: BTreeMap<String, Arc<dyn Source>> = BTreeMap::new();
    sources.insert(CURSEFORGE.to_owned(), source.clone());
    let scratch = tempfile::tempdir().unwrap();
    let ctx = FormatContext {
        game: Some(&game),
        sources: &sources,
        settings: Default::default(),
        links: Default::default(),
        reporter: &Silent,
        scratch: scratch.path(),
        env: None,
    };
    let input = pack(MANIFEST_JSON, &["overrides/config/thing.toml"]);
    assert!(CurseForgePack.detect(&input));
    assert!(CurseForgePack.supports(&game));
    assert_eq!(CurseForgePack.name(&input).as_deref(), Some("Sky Pack"));

    let shared = CurseForgePack.import(&ctx, &input).await.unwrap();
    assert_eq!(shared.name.as_deref(), Some("Sky Pack"));
    let env = shared.env.unwrap();
    assert_eq!(env["version"], "1.21.1");
    assert_eq!(env["loader"], "neoforge");
    assert_eq!(env["loader-version"], "21.1.172");

    // the same project twice is one mod; the optional one is off
    let mods: Vec<_> = shared
        .mods
        .iter()
        .filter(|m| m.source == CURSEFORGE)
        .map(|m| {
            (
                m.id.as_str(),
                m.name.as_str(),
                m.version.as_deref(),
                m.enabled,
            )
        })
        .collect();
    assert_eq!(
        mods,
        [
            ("238222", "Mod 238222", Some("File 5101366"), true),
            ("306612", "Mod 306612", Some("File 5200000"), false),
        ]
    );
    // names and version numbers are asked for once each, for every mod
    assert_eq!(*source.batches.lock().unwrap(), 2);
    assert!(shared.starting_files.is_some());
}

#[test]
fn other_zips_with_a_manifest_are_not_packs() {
    // a Thunderstore mod has a manifest.json too
    let input = pack(r#"{ "name": "SomeMod", "version_number": "1.0.0" }"#, &[]);
    assert!(!CurseForgePack.detect(&input));
}

#[test]
fn loaders_and_their_versions() {
    assert_eq!(split_loader("forge-47.2.0"), Some(("forge", "47.2.0")));
    assert_eq!(split_loader("fabric-0.16.9"), Some(("fabric", "0.16.9")));
    assert_eq!(
        split_loader("NeoForge-21.1.1"),
        Some(("neoforge", "21.1.1"))
    );
    assert_eq!(split_loader("rift-1.0"), None);
    let none = Minecraft {
        version: "1.20.1".to_owned(),
        mod_loaders: Vec::new(),
    };
    assert_eq!(pack_env(&none).unwrap()["loader"], "vanilla");
}
