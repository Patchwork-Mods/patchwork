//! Adding mods; see `Patchwork::add_mod`.

use super::relocate::AsIs;
use super::*;

/// Resolves every mod to `<id>.txt` in a folder, taking its time over it
/// as a real source would.
struct Slow(PathBuf);

#[async_trait::async_trait]
impl Source for Slow {
    fn id(&self) -> &str {
        "slow"
    }

    async fn resolve(
        &self,
        _: &SourceContext<'_>,
        id: &str,
        _: Option<&str>,
    ) -> Result<crate::source::ResolvedMod> {
        for _ in 0..10 {
            tokio::task::yield_now().await;
        }
        let path = self.0.join(format!("{id}.txt"));
        fs::write(&path, id).unwrap();
        Ok(crate::source::ResolvedMod {
            size: None,
            id: id.to_owned(),
            name: id.to_owned(),
            version: Some("1.0".to_owned()),
            artifact: ArtifactLocation::Path { path },
            format: ArtifactFormat::File,
            dependencies: Vec::new(),
            soft_dependencies: Vec::new(),
            incompatible: Default::default(),
            game_versions: None,
            env: Default::default(),
            kind: None,
        })
    }
}

#[tokio::test]
async fn mods_added_at_once_are_all_kept() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("mods");
    fs::create_dir_all(&dir).unwrap();
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .source(Slow(dir))
        .deployer(AsIs)
        .open()
        .unwrap();
    pw.add_game(new_game("my-game", "as-is")).unwrap();
    let profile = pw.create_profile("my-game", "default").unwrap();
    let add = |id: &str| {
        let spec = ModSpec {
            source: "slow".to_owned(),
            id: id.to_owned(),
            version: None,
        };
        pw.add_mod(&profile, spec, None, true)
    };

    let (a, b) = tokio::join!(add("a"), add("b"));
    a.unwrap();
    b.unwrap();

    let mut names: Vec<_> = pw
        .load_profile(&profile)
        .unwrap()
        .mods
        .into_iter()
        .map(|m| m.name)
        .collect();
    names.sort();
    assert_eq!(names, ["a", "b"]);
}
