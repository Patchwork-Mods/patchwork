use std::io::Write;
use std::sync::{Arc, Mutex};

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
        choices = ["fabric", "quilt", "vanilla"]
        default = "fabric"
        [env.loader-version]
        name = "Mod loader version"
        [sources.modrinth]
        [sources.url]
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

    /// Knows one version id's number, as if the other were unknown.
    async fn version_number(
        &self,
        _: &SourceContext<'_>,
        _: &str,
        version: &str,
    ) -> Result<Option<String>> {
        Ok((version == "u1OEbNKx").then(|| "mc1.21.1-0.6.13-fabric".to_owned()))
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

struct Urls;

#[async_trait]
impl Source for Urls {
    fn id(&self) -> &str {
        FALLBACK
    }

    async fn resolve(
        &self,
        _: &SourceContext<'_>,
        _: &str,
        _: Option<&str>,
    ) -> Result<ResolvedMod> {
        unreachable!("imports don't resolve")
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

fn pack(index: &str, extra: &[&str]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    zip.start_file(INDEX, SimpleFileOptions::default()).unwrap();
    zip.write_all(index.as_bytes()).unwrap();
    for name in extra {
        zip.start_file(*name, SimpleFileOptions::default()).unwrap();
        zip.write_all(b"x").unwrap();
    }
    zip.finish().unwrap().into_inner()
}

const INDEX_JSON: &str = r#"{
  "formatVersion": 1,
  "game": "minecraft",
  "versionId": "1.0.0",
  "name": "Cozy Pack",
  "files": [
    {
      "path": "mods/sodium-fabric-0.6.13+mc1.21.1.jar",
      "hashes": { "sha1": "a", "sha512": "b" },
      "env": { "client": "required", "server": "unsupported" },
      "downloads": ["https://cdn.modrinth.com/data/AANobbMI/versions/u1OEbNKx/sodium.jar"],
      "fileSize": 1
    },
    {
      "path": "mods/lithium.jar",
      "hashes": { "sha1": "c", "sha512": "d" },
      "downloads": ["https://cdn.modrinth.com/data/gvQqBUqZ/versions/abcdEFGH/lithium.jar"],
      "fileSize": 1
    },
    {
      "path": "mods/server-thing.jar",
      "hashes": { "sha1": "e", "sha512": "f" },
      "env": { "client": "unsupported", "server": "required" },
      "downloads": ["https://cdn.modrinth.com/data/SERVERxx/versions/11111111/s.jar"],
      "fileSize": 1
    },
    {
      "path": "mods/elsewhere-1.2.jar",
      "hashes": { "sha1": "g", "sha512": "h" },
      "env": { "client": "optional", "server": "optional" },
      "downloads": ["https://github.com/someone/elsewhere/releases/download/v1.2/elsewhere-1.2.jar"],
      "fileSize": 1
    }
  ],
  "dependencies": { "minecraft": "1.21.1", "fabric-loader": "0.16.14" }
}"#;

#[tokio::test]
async fn imports_a_modpack() {
    let game = minecraft();
    let mut sources: BTreeMap<String, Arc<dyn Source>> = BTreeMap::new();
    sources.insert(MODRINTH.to_owned(), Arc::new(FakeModrinth));
    sources.insert(FALLBACK.to_owned(), Arc::new(Urls));
    let scratch = tempfile::tempdir().unwrap();
    let warnings = Warnings::default();
    let ctx = FormatContext {
        game: Some(&game),
        sources: &sources,
        settings: Default::default(),
        links: Default::default(),
        reporter: &warnings,
        scratch: scratch.path(),
    };
    let input = pack(
        INDEX_JSON,
        &["overrides/config/sodium.json", "overrides/options.txt"],
    );
    assert!(Mrpack.detect(&input));
    assert!(Mrpack.supports(&game));

    let shared = Mrpack.import(&ctx, &input).await.unwrap();
    assert_eq!(shared.name.as_deref(), Some("Cozy Pack"));
    let env = shared.env.unwrap();
    assert_eq!(env["version"], "1.21.1");
    assert_eq!(env["loader"], "fabric");
    assert_eq!(env["loader-version"], "0.16.14");
    let mods: Vec<_> = shared
        .mods
        .iter()
        .map(|m| {
            (
                m.name.as_str(),
                m.source.as_str(),
                m.id.as_str(),
                m.version.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        mods,
        [
            (
                "Name of AANobbMI",
                "modrinth",
                "AANobbMI",
                Some("mc1.21.1-0.6.13-fabric")
            ),
            ("Name of gvQqBUqZ", "modrinth", "gvQqBUqZ", Some("abcdEFGH")),
            (
                "elsewhere-1.2",
                "url",
                "https://github.com/someone/elsewhere/releases/download/v1.2/elsewhere-1.2.jar",
                None
            ),
        ]
    );
    let warnings = warnings.0.into_inner().unwrap();
    assert!(
        warnings.iter().any(|w| w.contains("skipped the 2 files")),
        "{warnings:?}"
    );
    assert!(
        warnings.iter().any(|w| w.contains("1 file only servers")),
        "{warnings:?}"
    );
}

#[test]
fn reads_what_a_pack_needs() {
    let deps = |pairs: &[(&str, &str)]| -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    };
    let env = pack_env(&deps(&[("minecraft", "1.20.1"), ("forge", "47.4.0")])).unwrap();
    assert_eq!(env["loader"], "forge");
    let env = pack_env(&deps(&[("minecraft", "1.21.4")])).unwrap();
    assert_eq!(env["loader"], "vanilla");
    assert!(!env.contains_key("loader-version"));
    assert!(pack_env(&deps(&[("fabric-loader", "0.16.0")])).is_err());
    assert!(
        pack_env(&deps(&[
            ("minecraft", "1.21"),
            ("fabric-loader", "1"),
            ("quilt-loader", "1")
        ]))
        .is_err()
    );
    assert!(pack_env(&deps(&[("minecraft", "1.21"), ("liteloader", "1")])).is_err());
}

#[test]
fn only_format_1_minecraft_packs() {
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
    };
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let other = pack(
        r#"{"formatVersion": 2, "game": "minecraft", "name": "x"}"#,
        &[],
    );
    assert!(rt.block_on(Mrpack.import(&ctx, &other)).is_err());
    let other = pack(
        r#"{"formatVersion": 1, "game": "terraria", "name": "x"}"#,
        &[],
    );
    assert!(rt.block_on(Mrpack.import(&ctx, &other)).is_err());
}

#[tokio::test]
async fn overrides_come_along_as_a_mod_for_the_instance() {
    let mut game = minecraft();
    game.kinds.insert(
        INSTANCE_KIND.to_owned(),
        patchwork_core::game::KindDef {
            name: "Instance files".to_owned(),
            description: None,
            plural: None,
        },
    );
    let mut sources: BTreeMap<String, Arc<dyn Source>> = BTreeMap::new();
    sources.insert(MODRINTH.to_owned(), Arc::new(FakeModrinth));
    sources.insert(FALLBACK.to_owned(), Arc::new(Urls));
    let scratch = tempfile::tempdir().unwrap();
    let warnings = Warnings::default();
    let ctx = FormatContext {
        game: Some(&game),
        sources: &sources,
        settings: Default::default(),
        links: Default::default(),
        reporter: &warnings,
        scratch: scratch.path(),
    };
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let files: [(&str, &[u8]); 4] = [
        (INDEX, INDEX_JSON.as_bytes()),
        ("overrides/config/sodium.json", b"shared"),
        ("overrides/options.txt", b"both"),
        ("client-overrides/options.txt", b"client"),
    ];
    for (name, bytes) in files {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(bytes).unwrap();
    }
    let input = zip.finish().unwrap().into_inner();

    let shared = Mrpack.import(&ctx, &input).await.unwrap();
    let m = shared.mods.last().unwrap();
    assert_eq!(m.name, "Cozy Pack files");
    assert_eq!(m.source, LOCAL);
    assert_eq!(m.kind.as_deref(), Some(INSTANCE_KIND));
    let hash: patchwork_core::hash::ContentHash = m.id.parse().unwrap();
    let bundled = &shared.bundled[&hash];
    assert_eq!(
        store::hash_path(&bundled.path, ArtifactFormat::Dir).unwrap(),
        hash
    );
    let read = |rel: &str| fs::read_to_string(bundled.path.join(rel)).unwrap();
    assert_eq!(read("config/sodium.json"), "shared");
    // the client's own win
    assert_eq!(read("options.txt"), "client");
    let warnings = warnings.0.into_inner().unwrap();
    assert!(
        !warnings.iter().any(|w| w.contains("skipped")),
        "{warnings:?}"
    );
}
