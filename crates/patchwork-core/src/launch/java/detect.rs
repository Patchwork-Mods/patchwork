//! Finding the Javas installed on this computer, the way Prism Launcher
//! does: in the places each platform's packages, installers and tools put
//! them. A Java's version is read from the `release` file every modern
//! JDK and JRE has in its home folder, so nothing is run to find it; only
//! one without that file (an old Java 8) is asked, with
//! `-XshowSettings:properties`.

use std::cmp::Ordering;
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use serde::Serialize;

use crate::tr;

/// A Java found on this computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Installed {
    /// What to run: `javaw.exe` on Windows, so games don't open a console.
    pub exe: PathBuf,
    /// Its home folder, the one with `bin` in it.
    pub home: PathBuf,
    /// The whole version, like `21.0.5` or `1.8.0_392`.
    pub version: String,
    /// The version games ask for, like 21 or 8.
    pub major: u32,
    /// What it was built for, as Rust says it (`x86_64`, `aarch64`), if
    /// it says.
    pub arch: Option<String>,
    /// Who built it, like `Eclipse Adoptium`, if it says.
    pub vendor: Option<String>,
}

impl Installed {
    /// What to call it: `Java 21.0.5 (Eclipse Adoptium)`.
    pub fn label(&self) -> String {
        let version = self.version.as_str();
        let wrong_arch = self.arch.as_deref().filter(|a| !arch_fits(Some(a)));
        match (&self.vendor, wrong_arch) {
            (None, None) => tr!("java-installed", version = version),
            (Some(vendor), None) => tr!(
                "java-installed-vendor",
                version = version,
                vendor = vendor.as_str()
            ),
            (None, Some(arch)) => tr!("java-installed-wrong-arch", version = version, arch = arch),
            (Some(vendor), Some(arch)) => tr!(
                "java-installed-vendor-wrong-arch",
                version = version,
                vendor = vendor.as_str(),
                arch = arch
            ),
        }
    }

    /// Whether it can run on this computer, as far as it says.
    pub fn runs_here(&self) -> bool {
        arch_fits(self.arch.as_deref())
    }
}

/// How long a look around is trusted before looking again, so a form that
/// asks often doesn't go through every folder each time, while a Java
/// installed with patchwork open still turns up soon after.
const FRESH_FOR: Duration = Duration::from_secs(30);

/// The Javas on this computer, newest first. Looks again at most every
/// [`FRESH_FOR`].
pub fn installed() -> Vec<Installed> {
    static LAST: Mutex<Option<(Instant, Vec<Installed>)>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, found)) = &*last
        && at.elapsed() < FRESH_FOR
    {
        return found.clone();
    }
    let found = scan(&homes());
    *last = Some((Instant::now(), found.clone()));
    found
}

/// The Javas at `homes` (each a Java's home folder, or a folder of them),
/// newest first, each once however many ways it was found.
pub(crate) fn scan(homes: &[PathBuf]) -> Vec<Installed> {
    let mut seen = BTreeSet::new();
    let mut found = Vec::new();
    for home in homes {
        let candidates = match exe_in(home) {
            Some(_) => vec![home.clone()],
            // a folder of them, like /usr/lib/jvm
            None => children(home)
                .into_iter()
                .flat_map(|c| nested(&c))
                .collect(),
        };
        for home in candidates {
            let Some(java) = probe(&home) else { continue };
            let key = std::fs::canonicalize(&java.exe).unwrap_or_else(|_| java.exe.clone());
            if seen.insert(key) {
                found.push(java);
            }
        }
    }
    found.sort_by(|a, b| compare_versions(&b.version, &a.version));
    found
}

/// The Javas patchwork downloaded into `dir` (a provisioner's runtime
/// folder), newest first. They can be a few folders down, under names the
/// provisioner picks, so this looks for any Java home up to [`DEPTH`] in.
pub fn downloaded(dir: &Path) -> Vec<Installed> {
    const DEPTH: usize = 4;
    let mut homes = Vec::new();
    let mut level = vec![dir.to_owned()];
    for _ in 0..DEPTH {
        let mut next = Vec::new();
        for dir in level {
            for child in children(&dir) {
                match nested(&child).as_slice() {
                    [] => next.push(child),
                    found => homes.extend_from_slice(found),
                }
            }
        }
        level = next;
    }
    scan(&homes)
}

/// `home`, or the home inside it for layouts that put it further in: a
/// macOS bundle's `Contents/Home`, or a JDK 8's own `jre`.
fn nested(home: &Path) -> Vec<PathBuf> {
    let bundle = home.join("Contents/Home");
    if bundle.is_dir() {
        return vec![bundle];
    }
    if exe_in(home).is_some() {
        return vec![home.to_owned()];
    }
    let jre = home.join("jre");
    if exe_in(&jre).is_some() {
        return vec![jre];
    }
    Vec::new()
}

/// The folders in `dir`, by name.
fn children(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut dirs: Vec<_> = entries
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    dirs
}

/// The program to run in the Java at `home`, if there's one.
pub fn exe_in(home: &Path) -> Option<PathBuf> {
    let names: &[&str] = if cfg!(windows) {
        &["javaw.exe", "java.exe"]
    } else {
        &["java"]
    };
    names
        .iter()
        .map(|name| home.join("bin").join(name))
        .find(|p| p.is_file())
}

/// The Java at `home`, if there's one, with its version.
pub(crate) fn probe(home: &Path) -> Option<Installed> {
    let exe = exe_in(home)?;
    let info = match std::fs::read_to_string(home.join("release")) {
        Ok(text) => read_release(&text),
        Err(_) => None,
    }
    .or_else(|| ask(&exe))?;
    Some(Installed {
        major: major(&info.version)?,
        exe,
        home: home.to_owned(),
        version: info.version,
        arch: info.arch.map(|a| normalize_arch(&a)),
        vendor: info.vendor.filter(|v| !v.is_empty() && v != "N/A"),
    })
}

/// What a Java says about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Info {
    version: String,
    arch: Option<String>,
    vendor: Option<String>,
}

/// What a `release` file says: lines of `KEY="value"`.
fn read_release(text: &str) -> Option<Info> {
    let mut values = HashMap::new();
    for line in text.lines() {
        if let Some((key, value)) = line.split_once('=') {
            values.insert(key.trim(), value.trim().trim_matches('"').to_owned());
        }
    }
    Some(Info {
        version: values.remove("JAVA_VERSION").filter(|v| !v.is_empty())?,
        arch: values.remove("OS_ARCH").filter(|v| !v.is_empty()),
        vendor: values.remove("IMPLEMENTOR"),
    })
}

/// Asks the Java at `exe` what it is, for one without a `release` file.
/// The answer is kept for as long as the file is unchanged, since running
/// Java takes a moment.
fn ask(exe: &Path) -> Option<Info> {
    /// Each Java asked, when it was last changed, and what it said.
    type Asked = HashMap<PathBuf, (Option<SystemTime>, Option<Info>)>;
    static ASKED: OnceLock<Mutex<Asked>> = OnceLock::new();
    let modified = std::fs::metadata(exe).and_then(|m| m.modified()).ok();
    let asked = ASKED.get_or_init(Default::default);
    if let Some((when, info)) = asked.lock().unwrap_or_else(|e| e.into_inner()).get(exe)
        && *when == modified
    {
        return info.clone();
    }
    let info = run_properties(exe);
    asked
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(exe.to_owned(), (modified, info.clone()));
    info
}

/// Runs the Java at `exe` to print its properties, which it does to stderr.
fn run_properties(exe: &Path) -> Option<Info> {
    // javaw.exe has no console to print to
    let exe = match exe.file_name().and_then(|n| n.to_str()) {
        Some("javaw.exe") => exe.with_file_name("java.exe"),
        _ => exe.to_owned(),
    };
    let mut command = std::process::Command::new(exe);
    command
        .args(["-XshowSettings:properties", "-version"])
        .stdin(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let output = command.output().ok()?;
    read_properties(&String::from_utf8_lossy(&output.stderr))
}

/// What `-XshowSettings:properties` printed: lines of `    key = value`.
fn read_properties(text: &str) -> Option<Info> {
    let mut values = HashMap::new();
    for line in text.lines() {
        if let Some((key, value)) = line.split_once(" = ") {
            values.insert(key.trim(), value.trim().to_owned());
        }
    }
    Some(Info {
        version: values.remove("java.version")?,
        arch: values.remove("os.arch"),
        vendor: values.remove("java.vendor"),
    })
}

/// The major version of a whole one: 21 for `21.0.5`, 8 for `1.8.0_392`.
pub fn major(version: &str) -> Option<u32> {
    let mut parts = version.split(|c: char| !c.is_ascii_digit());
    match parts.next()?.parse().ok()? {
        1 => parts.next()?.parse().ok(),
        major => Some(major),
    }
}

/// Orders whole versions by their numbers: `1.8.0_392` before `1.8.0_402`.
pub fn compare_versions(a: &str, b: &str) -> Ordering {
    let numbers = |v: &str| -> Vec<u64> {
        v.split(|c: char| !c.is_ascii_digit())
            .filter_map(|n| n.parse().ok())
            .collect()
    };
    numbers(a).cmp(&numbers(b))
}

/// An architecture as Rust names it, whichever way Java put it.
fn normalize_arch(arch: &str) -> String {
    match arch.to_ascii_lowercase().as_str() {
        "amd64" | "x86_64" | "x64" => "x86_64".to_owned(),
        "aarch64" | "arm64" => "aarch64".to_owned(),
        "x86" | "i386" | "i486" | "i586" | "i686" => "x86".to_owned(),
        other => other.to_owned(),
    }
}

/// Whether a Java built for `arch` runs here; one that doesn't say is
/// given the benefit of the doubt.
fn arch_fits(arch: Option<&str>) -> bool {
    arch.is_none_or(|a| a == std::env::consts::ARCH)
}

/// The Java to run something that needs `wanted` with, of `installed`
/// (newest first): one of exactly that version, since older games can
/// break on newer Java, or else the next newer one. With no version
/// wanted, `preferred` (the system's own) if it's there, or else the
/// newest.
pub fn pick<'a>(
    installed: &'a [Installed],
    wanted: Option<u32>,
    preferred: Option<&Path>,
) -> Option<&'a Installed> {
    let usable = || installed.iter().filter(|j| j.runs_here());
    let Some(wanted) = wanted else {
        let preferred = preferred.and_then(|p| std::fs::canonicalize(p).ok());
        return preferred
            .and_then(|p| usable().find(|j| std::fs::canonicalize(&j.exe).ok() == Some(p.clone())))
            .or_else(|| usable().next());
    };
    usable().find(|j| j.major == wanted).or_else(|| {
        usable()
            .filter(|j| j.major > wanted)
            .min_by_key(|j| j.major)
    })
}

/// Where to look for Javas on this computer: each a Java's home or a
/// folder of them.
fn homes() -> Vec<PathBuf> {
    let mut homes = Vec::new();
    if let Some(home) = std::env::var_os("JAVA_HOME").filter(|h| !h.is_empty()) {
        homes.push(PathBuf::from(home));
    }
    if let Some(paths) = std::env::var_os("PATCHWORK_JAVA_PATHS") {
        homes.extend(listed_homes(&paths));
    }
    // the system's, from PATH, through any links to where it really is
    if let Some(exe) = on_path() {
        let real = std::fs::canonicalize(&exe).unwrap_or(exe);
        if let Some(home) = real.parent().and_then(Path::parent) {
            homes.push(home.to_owned());
        }
    }
    homes.extend(platform_homes());
    homes
}

/// The homes in a `PATH`-style list of Javas, like the one Nix packages
/// set in `PATCHWORK_JAVA_PATHS` (as nixpkgs does for Prism Launcher):
/// each a Java's program (`<home>/bin/java`), its home, or a folder of
/// them. A program is followed through links to its real home, which is
/// where Nix's JDKs keep their `release` file.
fn listed_homes(paths: &std::ffi::OsStr) -> Vec<PathBuf> {
    std::env::split_paths(paths)
        .filter(|p| !p.as_os_str().is_empty())
        .map(|p| {
            if !p.is_file() {
                return p;
            }
            let real = std::fs::canonicalize(&p).unwrap_or(p);
            match real.parent().and_then(Path::parent) {
                Some(home) => home.to_owned(),
                None => real,
            }
        })
        .collect()
}

/// The `java` on `PATH`: `javaw` on Windows, so the game doesn't open a
/// console.
pub fn on_path() -> Option<PathBuf> {
    let name = if cfg!(windows) { "javaw.exe" } else { "java" };
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|dir| dir.join(name))
        .find(|p| p.is_file())
}

/// Where each platform's packages, installers and tools put Javas.
fn platform_homes() -> Vec<PathBuf> {
    let Some(dirs) = directories::BaseDirs::new() else {
        return Vec::new();
    };
    let home = dirs.home_dir();
    // the same in every platform's own spot
    let mut found = vec![
        home.join(".jdks"),                   // IntelliJ
        home.join(".sdkman/candidates/java"), // SDKMAN!
        home.join(".gradle/jdks"),            // Gradle toolchains
        home.join(".asdf/installs/java"),     // asdf
        dirs.data_dir().join("mise/installs/java"),
        dirs.data_dir().join("PrismLauncher/java"),
    ];
    found.extend(mojang_runtimes(&dirs));

    #[cfg(windows)]
    {
        found.extend(windows_registry_homes());
        let program_files = ["ProgramFiles", "ProgramW6432", "ProgramFiles(x86)"]
            .into_iter()
            .filter_map(std::env::var_os)
            .map(PathBuf::from)
            .collect::<BTreeSet<_>>();
        for dir in program_files {
            for vendor in [
                "Java",
                "Eclipse Adoptium",
                "Eclipse Foundation",
                "AdoptOpenJDK",
                "Zulu",
                "Microsoft",
                "BellSoft",
                "Amazon Corretto",
                "Semeru",
            ] {
                found.push(dir.join(vendor));
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        found.push(PathBuf::from("/Library/Java/JavaVirtualMachines"));
        found.push(home.join("Library/Java/JavaVirtualMachines"));
        for brew in ["/opt/homebrew/opt", "/usr/local/opt"] {
            // Homebrew's openjdk, openjdk@17 and the like
            for formula in children(Path::new(brew)) {
                let name = formula.file_name().and_then(|n| n.to_str()).unwrap_or("");
                if name.starts_with("openjdk") {
                    found.push(formula.join("libexec/openjdk.jdk/Contents/Home"));
                }
            }
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        for dir in [
            "/usr/lib/jvm",
            "/usr/lib64/jvm",
            "/usr/lib32/jvm",
            "/usr/java",
            "/opt/java",
            "/opt/jdk",
            "/opt/jdks",
            // NixOS, where nothing is in /usr
            "/run/current-system/sw/lib/openjdk",
        ] {
            found.push(PathBuf::from(dir));
        }
        if let Some(user) = std::env::var_os("USER") {
            found.push(
                Path::new("/etc/profiles/per-user")
                    .join(user)
                    .join("lib/openjdk"),
            );
        }
        found.push(home.join(".nix-profile/lib/openjdk"));
        found.push(home.join(".var/app/org.prismlauncher.PrismLauncher/data/PrismLauncher/java"));
    }
    found
}

/// The Javas Mojang's launcher downloaded: `runtime/<component>/<platform>/<component>`
/// in its folder.
fn mojang_runtimes(dirs: &directories::BaseDirs) -> Vec<PathBuf> {
    #[cfg(windows)]
    let roots = [
        dirs.data_dir().join(".minecraft/runtime"),
        // the Microsoft Store's launcher
        dirs.data_local_dir()
            .join("Packages/Microsoft.4297127D64EC6_8wekyb3d8bbwe/LocalCache/Local/runtime"),
    ];
    #[cfg(target_os = "macos")]
    let roots = [dirs.data_dir().join("minecraft/runtime")];
    #[cfg(all(unix, not(target_os = "macos")))]
    let roots = [dirs.home_dir().join(".minecraft/runtime")];

    roots
        .iter()
        .flat_map(|root| children(root))
        .flat_map(|component| children(&component))
        .flat_map(|platform| children(&platform))
        .collect()
}

/// The Javas installers listed in the registry.
#[cfg(windows)]
fn windows_registry_homes() -> Vec<PathBuf> {
    use windows_registry::{Key, LOCAL_MACHINE};

    /// The value `name` in each key under `key`, or under `key\<each>\<sub>`.
    fn under(key: &Key, sub: &str, name: &str) -> Vec<PathBuf> {
        let Ok(versions) = key.keys() else {
            return Vec::new();
        };
        versions
            .filter_map(|version| {
                let path = if sub.is_empty() {
                    version
                } else {
                    format!(r"{version}\{sub}")
                };
                key.open(&path).ok()?.get_string(name).ok()
            })
            .map(PathBuf::from)
            .collect()
    }

    let mut found = Vec::new();
    for root in [r"SOFTWARE", r"SOFTWARE\WOW6432Node"] {
        let keys = [
            (r"JavaSoft\Java Runtime Environment", "", "JavaHome"),
            (r"JavaSoft\Java Development Kit", "", "JavaHome"),
            (r"JavaSoft\JRE", "", "JavaHome"),
            (r"JavaSoft\JDK", "", "JavaHome"),
            (r"Eclipse Adoptium\JRE", r"hotspot\MSI", "Path"),
            (r"Eclipse Adoptium\JDK", r"hotspot\MSI", "Path"),
            (r"Eclipse Foundation\JDK", r"hotspot\MSI", "Path"),
            (r"AdoptOpenJDK\JRE", r"hotspot\MSI", "Path"),
            (r"AdoptOpenJDK\JDK", r"hotspot\MSI", "Path"),
            (r"Microsoft\JDK", r"hotspot\MSI", "Path"),
            (r"Azul Systems\Zulu", "", "InstallationPath"),
            (r"BellSoft\Liberica", "", "InstallationPath"),
        ];
        for (key, sub, name) in keys {
            if let Ok(key) = LOCAL_MACHINE.open(format!(r"{root}\{key}")) {
                found.extend(under(&key, sub, name));
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_java(home: &Path, release: Option<&str>) {
        let bin = home.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let name = if cfg!(windows) { "javaw.exe" } else { "java" };
        std::fs::write(bin.join(name), "").unwrap();
        if let Some(release) = release {
            std::fs::write(home.join("release"), release).unwrap();
        }
    }

    fn release(version: &str, arch: &str) -> String {
        format!(
            "IMPLEMENTOR=\"Eclipse Adoptium\"\nJAVA_VERSION=\"{version}\"\nOS_ARCH=\"{arch}\"\n"
        )
    }

    #[test]
    fn majors() {
        assert_eq!(major("21.0.5"), Some(21));
        assert_eq!(major("1.8.0_392"), Some(8));
        assert_eq!(major("17"), Some(17));
        assert_eq!(major("25-ea"), Some(25));
        assert_eq!(major("abc"), None);
        assert_eq!(compare_versions("1.8.0_392", "1.8.0_402"), Ordering::Less);
        assert_eq!(compare_versions("21.0.5", "17.0.13"), Ordering::Greater);
    }

    #[test]
    fn reads_what_java_prints() {
        let printed = "Property settings:\n    java.vendor = Temurin\n    java.version = 1.8.0_402\n    os.arch = amd64\n\nopenjdk version \"1.8.0_402\"\n";
        assert_eq!(
            read_properties(printed),
            Some(Info {
                version: "1.8.0_402".to_owned(),
                arch: Some("amd64".to_owned()),
                vendor: Some("Temurin".to_owned()),
            })
        );
    }

    #[test]
    fn finds_javas_in_folders_of_them_once_each() {
        let tmp = tempfile::tempdir().unwrap();
        let jvm = tmp.path().join("jvm");
        let here = std::env::consts::ARCH;
        fake_java(&jvm.join("java-17"), Some(&release("17.0.13", here)));
        fake_java(&jvm.join("java-21"), Some(&release("21.0.5", here)));
        fake_java(
            &jvm.join("bundle/Contents/Home"),
            Some(&release("21.0.2", here)),
        );
        fake_java(&jvm.join("java-8/jre"), Some(&release("1.8.0_402", here)));
        std::fs::create_dir_all(jvm.join("not-java")).unwrap();

        // found as a home of its own and in the folder, but listed once
        let found = scan(&[jvm.join("java-21"), jvm.clone(), tmp.path().join("missing")]);
        let versions: Vec<_> = found.iter().map(|j| j.version.as_str()).collect();
        assert_eq!(versions, ["21.0.5", "21.0.2", "17.0.13", "1.8.0_402"]);
        assert_eq!(found[0].label(), "Java 21.0.5 (Eclipse Adoptium)");
        assert_eq!(found[3].major, 8);
        assert_eq!(found[3].home, jvm.join("java-8/jre"));
    }

    #[test]
    fn finds_listed_javas_by_program_or_home() {
        let tmp = tempfile::tempdir().unwrap();
        let here = std::env::consts::ARCH;
        let (a, b) = (tmp.path().join("jdk-21"), tmp.path().join("jdk-17"));
        fake_java(&a, Some(&release("21.0.5", here)));
        fake_java(&b, Some(&release("17.0.13", here)));
        let exe = exe_in(&a).unwrap();
        let list = std::env::join_paths([exe.as_path(), b.as_path()]).unwrap();
        let homes = listed_homes(&list);
        assert_eq!(homes, [a.canonicalize().unwrap(), b]);
        let versions: Vec<_> = scan(&homes).into_iter().map(|j| j.version).collect();
        assert_eq!(versions, ["21.0.5", "17.0.13"]);
    }

    #[test]
    fn finds_downloaded_javas_a_few_folders_down() {
        let tmp = tempfile::tempdir().unwrap();
        let runtime = tmp.path();
        let here = std::env::consts::ARCH;
        fake_java(
            &runtime.join("java/java-runtime-delta/21.0.7"),
            Some(&release("21.0.7", here)),
        );
        fake_java(
            &runtime.join("java/jre-legacy/8u51/jre.bundle/Contents/Home"),
            Some(&release("1.8.0_51", here)),
        );
        std::fs::create_dir_all(runtime.join("libraries/com/example")).unwrap();

        let found = downloaded(runtime);
        let versions: Vec<_> = found.iter().map(|j| j.version.as_str()).collect();
        assert_eq!(versions, ["21.0.7", "1.8.0_51"]);
        assert!(downloaded(&runtime.join("missing")).is_empty());
    }

    #[test]
    fn picks_the_version_wanted_or_the_next_newer() {
        let java = |version: &str, arch: &str| Installed {
            exe: PathBuf::from(format!("/jvm/{version}/bin/java")),
            home: PathBuf::from(format!("/jvm/{version}")),
            version: version.to_owned(),
            major: major(version).unwrap(),
            arch: Some(arch.to_owned()),
            vendor: None,
        };
        let here = std::env::consts::ARCH;
        let other = if here == "x86_64" {
            "aarch64"
        } else {
            "x86_64"
        };
        let installed = [
            java("25.0.1", other),
            java("21.0.5", here),
            java("21.0.2", here),
            java("17.0.13", here),
        ];
        let picked = |wanted| pick(&installed, wanted, None).map(|j| j.version.as_str());
        assert_eq!(picked(Some(21)), Some("21.0.5"));
        assert_eq!(picked(Some(17)), Some("17.0.13"));
        assert_eq!(picked(Some(8)), Some("17.0.13"));
        // the only 25 is for another kind of computer
        assert_eq!(picked(Some(25)), None);
        assert_eq!(picked(None), Some("21.0.5"));
        assert!(installed[0].label().contains("won't run here"));
    }
}
