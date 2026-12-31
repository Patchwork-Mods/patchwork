//! Doing a setup's [`Setup::steps`] once its files are downloaded.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::Command;

use sha1::{Digest, Sha1};

use super::sha1_of;
use crate::deploy::Os;
use crate::error::IoContext;
use crate::event::{Event, Meter, Reporter, Stage};
use crate::launch::{self, java::detect};
use crate::provision::{JavaStep, Setup, Step};
use crate::relpath::RelPath;
use crate::{Error, Result, tr};

/// How many lines of what a step printed go in the error when it fails.
const OUTPUT_LINES: usize = 25;

/// Does `setup`'s steps in `runtime`, unless they were done before (as
/// `marker` remembers) and what they make is still there.
pub(super) async fn run(
    reporter: &dyn Reporter,
    runtime: &Path,
    setup: &Setup,
    marker: &Path,
) -> Result<()> {
    let fhs = launch::fhs_wrapper(Os::current());
    run_with(reporter, runtime, setup, marker, fhs).await
}

async fn run_with(
    reporter: &dyn Reporter,
    runtime: &Path,
    setup: &Setup,
    marker: &Path,
    fhs: Option<PathBuf>,
) -> Result<()> {
    if setup.steps.is_empty() {
        return Ok(());
    }
    let digest = digest(&setup.steps)?;
    let done = fs::read_to_string(marker).is_ok_and(|d| d.trim() == digest)
        && setup.steps.iter().all(|step| match step {
            Step::Java(java) => outputs_ok(runtime, java),
            Step::Extract { to, .. } => to.under(runtime).is_file(),
        });
    if done {
        return Ok(());
    }
    let count = setup.steps.len();
    let meter = Meter::start(reporter, Stage::SetUp, count, None);
    for (i, step) in setup.steps.iter().enumerate() {
        if i > 0 {
            meter.update(true, |p| p.done = i);
        }
        match step {
            Step::Extract { from, entry, to } => extract(runtime, from, entry, to)?,
            Step::Java(java) => {
                if !java.outputs.is_empty() && outputs_ok(runtime, java) {
                    continue;
                }
                reporter.report(Event::Building {
                    step: tr!(
                        "setup-step-of",
                        step = java.name.as_str(),
                        number = i + 1,
                        count = count
                    ),
                });
                let runtime = runtime.to_owned();
                let java = java.clone();
                let fhs = fhs.clone();
                tokio::task::spawn_blocking(move || run_java(&runtime, &java, fhs.as_deref()))
                    .await
                    .map_err(|e| {
                        Error::invalid(tr!("setup-step-stopped", error = e.to_string()))
                    })??;
            }
        }
    }
    meter.finish();
    if let Some(dir) = marker.parent() {
        fs::create_dir_all(dir).at(dir)?;
    }
    fs::write(marker, digest).at(marker)
}

fn digest(steps: &[Step]) -> Result<String> {
    let mut hasher = Sha1::new();
    hasher.update(serde_json::to_vec(steps)?);
    Ok(format!("{:x}", hasher.finalize()))
}

/// Whether everything `java` makes is in `runtime`, with the right sha1
/// where it's known.
fn outputs_ok(runtime: &Path, java: &JavaStep) -> bool {
    java.outputs.iter().all(|(path, sha1)| {
        let path = path.under(runtime);
        path.is_file()
            && sha1.as_ref().is_none_or(|expected| {
                sha1_of(&path).is_ok_and(|found| found.eq_ignore_ascii_case(expected))
            })
    })
}

fn extract(runtime: &Path, from: &RelPath, entry: &str, to: &RelPath) -> Result<()> {
    let archive = from.under(runtime);
    let dest = to.under(runtime);
    let bad = |e: zip::result::ZipError| Error::parse(&archive, e);
    let mut zip = zip::ZipArchive::new(File::open(&archive).at(&archive)?).map_err(bad)?;
    let mut file = zip.by_name(entry).map_err(bad)?;
    let dir = dest.parent().unwrap_or(runtime);
    fs::create_dir_all(dir).at(dir)?;
    let mut tmp = tempfile::Builder::new()
        .suffix(".tmp")
        .tempfile_in(dir)
        .at(dir)?;
    io::copy(&mut file, &mut tmp).at(&dest)?;
    tmp.persist(&dest).map_err(|e| e.error).at(&dest)?;
    Ok(())
}

/// Runs `java` in `runtime`, through `fhs` if there is one (see
/// [`launch::fhs_wrapper`]), and checks it made what it says.
fn run_java(runtime: &Path, java: &JavaStep, fhs: Option<&Path>) -> Result<()> {
    let exe = java_exe(runtime, java)?;
    let jar = java.jar.under(runtime);
    let main_class = main_class(&jar)?;
    let separator = match Os::current() {
        Os::Windows => ";",
        _ => ":",
    };
    let classpath = std::iter::once(&java.jar)
        .chain(&java.classpath)
        .map(|p| p.under(runtime).to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join(separator);
    let root = runtime.to_string_lossy();
    let mut args = vec!["-cp".to_owned(), classpath, main_class];
    args.extend(java.args.iter().map(|a| a.replace("${runtime}", &root)));
    let mut command = match fhs {
        Some(fhs) => {
            let mut command = Command::new(fhs);
            command.arg(&exe);
            command
        }
        None => Command::new(&exe),
    };
    command.args(&args).current_dir(runtime);
    let output = command.output().at(&exe)?;
    if !output.status.success() {
        let mut printed = String::from_utf8_lossy(&output.stdout).into_owned();
        printed.push_str(&String::from_utf8_lossy(&output.stderr));
        let lines: Vec<&str> = printed.lines().collect();
        let tail = lines[lines.len().saturating_sub(OUTPUT_LINES)..].join("\n");
        return Err(Error::invalid(tr!(
            "setup-failed",
            step = java.name.as_str(),
            status = output.status.to_string(),
            output = tail.to_string()
        )));
    }
    for (path, sha1) in &java.outputs {
        let path = path.under(runtime);
        if !path.is_file() {
            return Err(Error::invalid(tr!(
                "setup-didnt-make",
                step = java.name.as_str(),
                path = path.display().to_string()
            )));
        }
        if let Some(expected) = sha1 {
            let found = sha1_of(&path)?;
            if !found.eq_ignore_ascii_case(expected) {
                let _ = fs::remove_file(&path);
                return Err(Error::invalid(tr!(
                    "setup-wrong-output",
                    step = java.name.as_str(),
                    path = path.display().to_string(),
                    found = found.to_string(),
                    expected = expected.to_string()
                )));
            }
        }
    }
    Ok(())
}

/// The Java to run `java` with: the one it says in `runtime`, or else an
/// installed one of the version it needs.
fn java_exe(runtime: &Path, java: &JavaStep) -> Result<PathBuf> {
    if let Some(exe) = &java.java_exe {
        let exe = exe.under(runtime);
        if exe.is_file() {
            return Ok(exe);
        }
    }
    let installed = detect::installed();
    let on_path = detect::on_path();
    if let Some(found) = detect::pick(&installed, java.java, on_path.as_deref()) {
        return Ok(found.exe.clone());
    }
    if java.java.is_none()
        && let Some(exe) = on_path
    {
        return Ok(exe);
    }
    Err(Error::invalid(match java.java {
        Some(version) => tr!("setup-no-java-version", version = version.to_string()),
        None => tr!("setup-no-java"),
    }))
}

/// The class `jar`'s manifest says to run.
fn main_class(jar: &Path) -> Result<String> {
    let bad = |e: zip::result::ZipError| Error::parse(jar, e);
    let mut zip = zip::ZipArchive::new(File::open(jar).at(jar)?).map_err(bad)?;
    let mut manifest = String::new();
    zip.by_name("META-INF/MANIFEST.MF")
        .map_err(bad)?
        .read_to_string(&mut manifest)
        .at(jar)?;
    manifest_main_class(&manifest)
        .ok_or_else(|| Error::invalid(tr!("jar-no-main", path = jar.display().to_string())))
}

/// `Main-Class` in a jar's manifest, whose long lines go on in lines that
/// start with a space.
fn manifest_main_class(manifest: &str) -> Option<String> {
    let mut lines = manifest.lines().peekable();
    while let Some(line) = lines.next() {
        let Some(value) = line.strip_prefix("Main-Class:") else {
            continue;
        };
        let mut value = value.trim_start().trim_end_matches('\r').to_owned();
        while let Some(more) = lines.next_if(|l| l.starts_with(' ')) {
            value.push_str(more[1..].trim_end_matches('\r'));
        }
        return Some(value.trim().to_owned()).filter(|v| !v.is_empty());
    }
    None
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::io::Write;

    use super::*;
    use crate::event::Silent;
    use crate::provision::{JavaLaunch, Launch};

    #[test]
    fn main_class_from_manifest() {
        let manifest = "Manifest-Version: 1.0\r\nMain-Class: net.minecraftforge.installe\r\n rtools.ConsoleTool\r\nName: x\r\n";
        assert_eq!(
            manifest_main_class(manifest).as_deref(),
            Some("net.minecraftforge.installertools.ConsoleTool")
        );
        assert_eq!(manifest_main_class("Manifest-Version: 1.0\n"), None);
    }

    fn rel(path: &str) -> RelPath {
        RelPath::new(path).unwrap()
    }

    /// Writes a zip of `files` to `path`.
    fn zip(path: &Path, files: &[(&str, &str)]) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut zip = zip::ZipWriter::new(File::create(path).unwrap());
        for (name, body) in files {
            zip.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(body.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
    }

    /// A "Java" that notes each time it's run in `runs`, and writes
    /// what's after `--out` into the file after it.
    #[cfg(unix)]
    const FAKE_JAVA: &str = r#"#!/bin/sh
echo "$@" >> "$(dirname "$0")/runs"
while [ $# -gt 0 ]; do
  if [ "$1" = --out ]; then printf made > "$2"; fi
  if [ "$1" = --fail ]; then echo "it went wrong" >&2; exit 3; fi
  shift
done
"#;

    #[cfg(unix)]
    #[tokio::test]
    async fn steps_extract_and_run_java_once() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let runtime = tmp.path();
        let java = runtime.join("java/bin/java");
        fs::create_dir_all(java.parent().unwrap()).unwrap();
        fs::write(&java, FAKE_JAVA).unwrap();
        fs::set_permissions(&java, fs::Permissions::from_mode(0o755)).unwrap();
        zip(
            &runtime.join("tool.jar"),
            &[("META-INF/MANIFEST.MF", "Main-Class: tool.Main\n")],
        );
        zip(
            &runtime.join("installer.jar"),
            &[("data/patch.lzma", "patch")],
        );

        let step = |args: &[&str]| JavaStep {
            name: "Tool".to_owned(),
            java: None,
            java_exe: Some(rel("java/bin/java")),
            jar: rel("tool.jar"),
            classpath: vec![rel("lib.jar")],
            args: args.iter().map(|a| a.to_string()).collect(),
            outputs: BTreeMap::from([(rel("out/patched.jar"), None)]),
        };
        let mut setup = Setup {
            id: "x".to_owned(),
            files: Vec::new(),
            steps: vec![
                Step::Extract {
                    from: rel("installer.jar"),
                    entry: "data/patch.lzma".to_owned(),
                    to: rel("data/patch.lzma"),
                },
                Step::Java(step(&[
                    "--in",
                    "${runtime}/data/patch.lzma",
                    "--out",
                    "${runtime}/out/patched.jar",
                ])),
            ],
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
        fs::create_dir_all(runtime.join("out")).unwrap();
        let marker = runtime.join("setups/x.steps");
        run_with(&Silent, runtime, &setup, &marker, None)
            .await
            .unwrap();
        assert_eq!(
            fs::read_to_string(runtime.join("data/patch.lzma")).unwrap(),
            "patch"
        );
        assert_eq!(
            fs::read_to_string(runtime.join("out/patched.jar")).unwrap(),
            "made"
        );
        let root = runtime.display();
        assert_eq!(
            fs::read_to_string(runtime.join("java/bin/runs")).unwrap(),
            format!(
                "-cp {root}/tool.jar:{root}/lib.jar tool.Main --in {root}/data/patch.lzma --out {root}/out/patched.jar\n"
            )
        );

        // done, so not done again
        run_with(&Silent, runtime, &setup, &marker, None)
            .await
            .unwrap();
        assert_eq!(
            fs::read_to_string(runtime.join("java/bin/runs"))
                .unwrap()
                .lines()
                .count(),
            1
        );
        // unless what it made goes missing
        fs::remove_file(runtime.join("out/patched.jar")).unwrap();
        run_with(&Silent, runtime, &setup, &marker, None)
            .await
            .unwrap();
        assert_eq!(
            fs::read_to_string(runtime.join("java/bin/runs"))
                .unwrap()
                .lines()
                .count(),
            2
        );

        // a step that fails says what it printed
        fs::remove_file(runtime.join("out/patched.jar")).unwrap();
        setup.steps[1] = Step::Java(step(&["--fail"]));
        let err = run_with(&Silent, runtime, &setup, &marker, None)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("it went wrong"), "{err}");
        // and one with the wrong sha1 has its file removed
        let mut wrong = step(&["--out", "${runtime}/out/patched.jar"]);
        wrong
            .outputs
            .insert(rel("out/patched.jar"), Some("0".repeat(40)));
        setup.steps[1] = Step::Java(wrong);
        let err = run_with(&Silent, runtime, &setup, &marker, None)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("sha1"), "{err}");
        assert!(!runtime.join("out/patched.jar").exists());
    }
}
