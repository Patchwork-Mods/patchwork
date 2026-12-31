//! The FTL extension, ported to WebAssembly (`wasm/ftl`), run through the
//! built-in one's (`patchwork-ftl`) deploy scenarios: both have to build
//! the same archive and place the same files, with the same warnings.
//! `compare_speed` (ignored) times both on a real game and mods.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufReader, Cursor, Write};
use std::path::Path;
use std::sync::{Arc, OnceLock};
use std::time::Instant;

use patchwork_core::ext::testing::TestGame;
use patchwork_core::ext::{Extension, Registrar};
use patchwork_ftl::pkg::{self, Data};

use super::WasmExtension;
use super::tests::component;

#[derive(Clone)]
struct Shared(Arc<WasmExtension>);

impl Extension for Shared {
    fn id(&self) -> &'static str {
        self.0.id()
    }

    fn register(&self, ext: &mut Registrar<'_>) {
        self.0.register(ext)
    }
}

fn wasm() -> Shared {
    static LOADED: OnceLock<Shared> = OnceLock::new();
    LOADED
        .get_or_init(|| Shared(Arc::new(WasmExtension::load(&component("ftl")).unwrap())))
        .clone()
}

/// The bytes of an archive of `files`.
fn archive(files: &[(&str, &str)]) -> Vec<u8> {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("ftl.dat");
    let files: Vec<_> = files
        .iter()
        .map(|(p, c)| (p.to_string(), Data::Bytes(c.as_bytes().to_vec())))
        .collect();
    pkg::write(&path, None, &files).unwrap();
    std::fs::read(path).unwrap()
}

/// The files in the archive at `path`, by path, and the order they're
/// listed in.
fn contents(path: &Path) -> Vec<(String, Vec<u8>)> {
    let mut file = File::open(path).unwrap();
    let index = pkg::read_index(&mut BufReader::new(&mut file)).unwrap();
    index
        .into_iter()
        .map(|e| {
            let bytes = pkg::read_entry(&mut file, e.offset, e.size).unwrap();
            (e.path, bytes)
        })
        .collect()
}

/// A zip of `files`, compressed, as mods' `.ftl`s are.
fn zip(files: &[(&str, &str)]) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    let mut zip = zip::ZipWriter::new(&mut out);
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (path, contents) in files {
        zip.start_file(*path, options).unwrap();
        zip.write_all(contents.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
    out.into_inner()
}

const BLUEPRINTS: &str =
    "<FTL><weaponBlueprint name=\"A\"><damage>1</damage></weaponBlueprint></FTL>";

const SCRIPT: &str = "#!/bin/sh\nhere=\"$(dirname \"$0\")\"\nexec \"$here/FTL.amd64\" \"$@\"\n";

fn game(g: TestGame) -> TestGame {
    g.game_file(
        "data/ftl.dat",
        archive(&[
            ("data/blueprints.xml", BLUEPRINTS),
            ("img/a.png", "old"),
            ("data/text.xml", "<FTL></FTL>"),
        ]),
    )
}

fn linux_game(g: TestGame) -> TestGame {
    game(g)
        .game_file("data/FTL.amd64", "elf")
        .game_file("data/FTL", SCRIPT)
}

/// A placed file, by whom, and what's there afterwards: an archive's
/// files, in order, or the file's bytes.
type Placed = (String, Option<String>, Vec<(String, Vec<u8>)>);

/// What a deploy came to, to compare.
#[derive(Debug, PartialEq)]
enum Outcome {
    Deployed {
        placed: Vec<Placed>,
        warnings: Vec<String>,
        /// Which placed files can be run.
        executable: Vec<String>,
        /// Whether the deploy looks current right after it.
        current: bool,
    },
    Failed(String),
}

fn outcome(t: &TestGame) -> Outcome {
    let plan = match t.deploy() {
        Ok(plan) => plan,
        Err(e) => return Outcome::Failed(e.to_string()),
    };
    let mut executable = Vec::new();
    let placed = plan
        .placed()
        .into_iter()
        .map(|path| {
            let by = plan.placed_by(&path).map(str::to_owned);
            let full = t.path(&path);
            let what = if path.ends_with("ftl.dat") {
                contents(&full)
            } else {
                vec![(String::new(), std::fs::read(&full).unwrap())]
            };
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = std::fs::metadata(&full).unwrap().permissions().mode();
                if mode & 0o111 == 0o111 {
                    executable.push(path.clone());
                }
            }
            (path, by, what)
        })
        .collect();
    let current =
        t.patchwork().deploy_status(t.profile()).unwrap() == patchwork_core::DeployStatus::Deployed;
    Outcome::Deployed {
        placed,
        warnings: plan.warnings().to_vec(),
        executable,
        current,
    }
}

/// Sets the same game up with the built-in extension and the ported one,
/// runs `then` on each, and checks they come out the same. Returns the
/// ported one's outcome.
fn same<R: PartialEq + std::fmt::Debug>(
    setup: impl Fn(TestGame) -> TestGame,
    then: impl Fn(&TestGame) -> R,
) -> R {
    let native = setup(TestGame::builtin("ftl").extension(patchwork_ftl::Ftl));
    let ported = setup(TestGame::builtin("ftl").extension(wasm()));
    let ported = then(&ported);
    assert_eq!(then(&native), ported);
    ported
}

fn deployed(o: &Outcome) -> (&[Placed], &[String]) {
    match o {
        Outcome::Deployed {
            placed, warnings, ..
        } => (placed, warnings),
        Outcome::Failed(e) => panic!("{e}"),
    }
}

#[test]
fn patches_mods_into_the_archive_in_load_order() {
    let o = same(
        |g| {
            game(g)
                .mod_files(
                    "First",
                    [
                        (
                            "data/blueprints.xml.append",
                            "<mod:findName type=\"weaponBlueprint\" name=\"A\"><mod-overwrite:damage>2</mod-overwrite:damage></mod:findName>",
                        ),
                        ("IMG/A.png", "new"),
                        ("mod-appendix/metadata.xml", "<metadata/>"),
                        ("data/layout.txt", "a\nb"),
                        ("data/text.xml.rawappend", "<FTL><text name=\"x\">raw</text></FTL>"),
                    ],
                )
                .mod_files(
                    "Second",
                    [(
                        "Second v1.0/data/blueprints.xml.append",
                        "<mod:findName type=\"weaponBlueprint\" name=\"A\"><mod-append:extra/></mod:findName><weaponBlueprint name=\"B\"/>",
                    )],
                )
        },
        |t| {
            let first = outcome(t);
            // Taking every mod out puts the game's own archive back.
            t.set_enabled("First", false).unwrap();
            t.set_enabled("Second", false).unwrap();
            t.deploy().unwrap();
            assert_eq!(
                contents(&t.path("data/ftl.dat"))[0].1,
                BLUEPRINTS.as_bytes()
            );
            first
        },
    );
    let (placed, warnings) = deployed(&o);
    assert!(warnings.is_empty(), "{warnings:?}");
    let files: BTreeMap<_, _> = placed[0].2.iter().cloned().collect();
    assert_eq!(
        files["data/blueprints.xml"],
        b"<FTL><weaponBlueprint name=\"A\"><damage>2</damage><extra /></weaponBlueprint><weaponBlueprint name=\"B\" /></FTL>"
    );
    assert_eq!(files["data/layout.txt"], b"a\r\nb");
}

#[test]
fn opens_ftl_files_in_a_mod() {
    let hyperspace = zip(&[
        ("data/hyperspace.xml", "<FTL><version>1</version></FTL>"),
        ("data/blueprints.xml.append", "<b/>"),
        ("mod-appendix/metadata.xml", "<metadata/>"),
    ]);
    let o = same(
        |g| {
            game(g).mod_files(
                "Hyperspace",
                [
                    ("Hyperspace.ftl", hyperspace.clone()),
                    ("README.txt", b"read me".to_vec()),
                ],
            )
        },
        |t| {
            let first = outcome(t);
            // Again, from what was unpacked the first time.
            t.set_enabled("Hyperspace", false).unwrap();
            t.deploy().unwrap();
            t.set_enabled("Hyperspace", true).unwrap();
            assert_eq!(outcome(t), first);
            first
        },
    );
    let files: BTreeMap<_, _> = deployed(&o).0[0].2.iter().cloned().collect();
    assert_eq!(
        files["data/hyperspace.xml"],
        b"<FTL><version>1</version></FTL>"
    );
}

#[test]
fn applies_mods_to_the_archive_ftlman_kept() {
    same(
        |g| {
            game(g)
                .game_file(
                    "data/ftl.dat.vanilla",
                    archive(&[("data/blueprints.xml", "<FTL></FTL>")]),
                )
                .mod_files("Mod", [("data/blueprints.xml.append", "<b/>")])
        },
        outcome,
    );
}

#[test]
fn reports_problems_the_same() {
    let o = same(
        |g| {
            game(g)
                .mod_files("Loose", [("readme.txt", "hi")])
                .mod_files(
                    "Broken",
                    [(
                        "data/blueprints.xml.append",
                        "<mod:findName type=\"weaponBlueprint\" name=\"nope\" panic=\"true\"/>",
                    )],
                )
        },
        |t| {
            let failed = outcome(t);
            assert!(
                matches!(&failed, Outcome::Failed(e) if e.contains("Broken: data/blueprints.xml.append")),
                "{failed:?}"
            );
            t.set_enabled("Broken", false).unwrap();
            outcome(t)
        },
    );
    assert!(deployed(&o).1[0].starts_with("Loose has no data/, audio/, fonts/ or img/ folder"));

    let o = same(|g| g.mod_files("Mod", [("data/a.xml", "<a/>")]), outcome);
    assert!(matches!(&o, Outcome::Failed(e) if e.contains("ftl.dat wasn't found")));
}

/// Hyperspace's Linux and Windows release zips, as unpacked.
fn hyperspace(platform: &str) -> Vec<(&'static str, Vec<u8>)> {
    let ftl = zip(&[("data/hyperspace.xml", "<FTL/>")]);
    let mut files = vec![("Hyperspace.ftl", ftl), ("README.txt", b"hi".to_vec())];
    match platform {
        "Linux" => files.extend([
            ("Linux/Hyperspace.1.6.12.amd64.so", b"gog".to_vec()),
            ("Linux/Hyperspace.1.6.13.amd64.so", b"steam".to_vec()),
        ]),
        _ => files.extend([
            (
                "Windows - Extract these files into where FTLGame.exe is/Hyperspace.dll",
                b"hs".to_vec(),
            ),
            (
                "Windows - Extract these files into where FTLGame.exe is/xinput1_4.dll",
                b"proxy".to_vec(),
            ),
        ]),
    }
    files
}

#[test]
fn preloads_hyperspace_for_steams_linux_build() {
    let o = same(
        |g| linux_game(g).mod_files("Hyperspace", hyperspace("Linux")),
        |t| {
            File::options()
                .write(true)
                .open(t.path("data/FTL.amd64"))
                .unwrap()
                .set_len(72_443_660)
                .unwrap();
            let deployed = outcome(t);
            t.set_enabled("Hyperspace", false).unwrap();
            t.deploy().unwrap();
            assert_eq!(t.read("data/FTL").unwrap(), SCRIPT);
            deployed
        },
    );
    let Outcome::Deployed {
        placed,
        executable,
        current,
        ..
    } = &o
    else {
        panic!("{o:?}")
    };
    assert_eq!(placed[1].0, "data/Hyperspace.1.6.13.amd64.so");
    assert!(*current);
    #[cfg(unix)]
    assert_eq!(executable, &["data/FTL"]);
    #[cfg(not(unix))]
    let _ = executable;
}

#[test]
fn places_hyperspace_for_other_linux_builds_and_windows() {
    same(
        |g| linux_game(g).mod_files("Hyperspace", hyperspace("Linux")),
        outcome,
    );
    let o = same(
        |g| {
            game(g)
                .game_file("FTLGame.exe", "exe")
                .mod_files("Hyperspace", hyperspace("Windows"))
        },
        outcome,
    );
    assert!(deployed(&o).1[0].starts_with("Hyperspace needs FTL 1.6.9 on Windows"));
}

#[test]
fn warns_about_code_for_another_platform() {
    same(
        |g| {
            game(g)
                .game_file("FTLGame.exe", "exe")
                .mod_files("Hyperspace", hyperspace("Linux"))
        },
        outcome,
    );
    let o = same(
        |g| linux_game(g).mod_files("Hyperspace", [("Hyperspace.1.6.9.amd64.so", "old")]),
        outcome,
    );
    assert!(deployed(&o).1[0].contains("Hyperspace for FTL 1.6.9, but this is FTL 1.6.12"));
}

/// A BPS patch from `source` to `target` that just writes `target` out.
fn bps(source: &[u8], target: &[u8]) -> Vec<u8> {
    fn number(mut n: u64, out: &mut Vec<u8>) {
        loop {
            let low = (n & 0x7f) as u8;
            n >>= 7;
            if n == 0 {
                out.push(0x80 | low);
                return;
            }
            out.push(low);
            n -= 1;
        }
    }
    let mut patch = b"BPS1".to_vec();
    number(source.len() as u64, &mut patch);
    number(target.len() as u64, &mut patch);
    number(0, &mut patch);
    // TargetRead, the whole target.
    number(((target.len() as u64 - 1) << 2) | 1, &mut patch);
    patch.extend_from_slice(target);
    patch.extend_from_slice(&crc32fast::hash(source).to_le_bytes());
    patch.extend_from_slice(&crc32fast::hash(target).to_le_bytes());
    let crc = crc32fast::hash(&patch);
    patch.extend_from_slice(&crc.to_le_bytes());
    patch
}

#[test]
fn rolls_the_windows_exe_back() {
    let patch = bps(b"the store's exe", b"FTL 1.6.9");
    let rollback = |patch: Vec<u8>| {
        vec![
            ("FTL-Version-Rollback-main/README.md", b"hi".to_vec()),
            (
                "FTL-Version-Rollback-main/patch/Other.bps",
                b"not one".to_vec(),
            ),
            ("FTL-Version-Rollback-main/patch/Steam-1.6.14.bps", patch),
        ]
    };
    let o = same(
        |g| {
            game(g)
                .game_file("FTLGame.exe", "the store's exe")
                .mod_files("Hyperspace", hyperspace("Windows"))
                .mod_files("Rollback", rollback(patch.clone()))
        },
        |t| {
            let first = outcome(t);
            // Deploying again finds the game's own exe in its backup.
            t.set_enabled("Hyperspace", false).unwrap();
            let again = outcome(t);
            assert_eq!(t.read("FTLGame.exe").unwrap(), "FTL 1.6.9");
            (first, again)
        },
    );
    let (placed, _) = deployed(&o.0);
    assert_eq!(placed[0].0, "FTLGame.exe");
    assert_eq!(placed[0].2[0].1, b"FTL 1.6.9");

    // An exe none of the patches is for, and the Linux game.
    same(
        |g| {
            game(g)
                .game_file("FTLGame.exe", "exe")
                .mod_files("Rollback", rollback(patch.clone()))
        },
        outcome,
    );
    same(
        |g| linux_game(g).mod_files("Rollback", rollback(patch.clone())),
        outcome,
    );
}

/// Builds `PATCHWORK_FTL_GAME` (a copy of the game's folder, with
/// `data/ftl.dat`) with the mods in `PATCHWORK_FTL_MODS` (folders or
/// archives, separated by `:`, in load order) through the built-in extension and the
/// ported one, and says how long each took. Both have to build the same
/// archive. Run it with `--release --nocapture`.
#[test]
#[ignore = "needs FTL and mods; see the doc comment"]
fn compare_speed() {
    let var = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("set {name}"));
    let game_dir = std::path::PathBuf::from(var("PATCHWORK_FTL_GAME"));
    let mods: Vec<String> = var("PATCHWORK_FTL_MODS")
        .split(':')
        .map(str::to_owned)
        .collect();
    let setup = |g: TestGame| {
        let mut g = g;
        for file in ["data/ftl.dat", "data/FTL.amd64", "data/FTL"] {
            let path = game_dir.join(file);
            if path.is_file() {
                g = g.game_file(file, std::fs::read(path).unwrap());
            }
        }
        for (i, m) in mods.iter().enumerate() {
            g = g.mod_from_dir(&format!("{i} {}", file_name(m)), m);
        }
        g
    };
    let time = |t: &TestGame| {
        let start = Instant::now();
        t.deploy().unwrap();
        start.elapsed()
    };
    // Loading, which compiles the component.
    let start = Instant::now();
    let loaded = wasm();
    eprintln!("loading the component: {:.2?}", start.elapsed());
    let native = setup(TestGame::builtin("ftl").extension(patchwork_ftl::Ftl));
    let ported = setup(TestGame::builtin("ftl").extension(loaded));
    // The first deploy adds the mods to the store and unpacks `.ftl`s too.
    // After it, the last mod is taken out and put back, so each deploy
    // builds, from what's already there; the fastest of those is the
    // build's speed, give or take copying the archive into the game.
    let last = format!("{} {}", mods.len() - 1, file_name(mods.last().unwrap()));
    let tries = 4;
    let mut fastest = [std::time::Duration::MAX; 2];
    for (i, t) in [&native, &ported].into_iter().enumerate() {
        eprintln!("{}, first: {:.2?}", ["built-in", "WebAssembly"][i], time(t));
    }
    for n in 0..tries {
        for (i, t) in [&native, &ported].into_iter().enumerate() {
            t.set_enabled(&last, n % 2 == 1).unwrap();
            fastest[i] = fastest[i].min(time(t));
        }
    }
    eprintln!(
        "fastest of {tries}: built-in {:.2?}, WebAssembly {:.2?}",
        fastest[0], fastest[1]
    );
    let (a, b) = (
        contents(&native.path("data/ftl.dat")),
        contents(&ported.path("data/ftl.dat")),
    );
    assert!(a.len() == b.len() && a == b, "the archives differ");
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}
