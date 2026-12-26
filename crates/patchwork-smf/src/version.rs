//! SMF 3's references to other mods, `Id@range`: the mod's manifest id
//! and which of its versions are meant. SMF 3 reads the range as Cargo
//! does (semver's `VersionReq`), whatever its documentation says of npm, so
//! a plain `1.0.0` means `^1.0.0` (any 1.x.x from 1.0.0), and `1.2.0-1.3.1`
//! is `^` a pre-release of 1.2.0 rather than a span. A reference without an `@`,
//! or with a range that can't be read, refers to nothing, as in SMF 3.

use semver::{Version, VersionReq};

/// A reference's id and range (empty if it has none).
pub fn split_ref(reference: &str) -> (&str, &str) {
    match reference.split_once('@') {
        Some((id, range)) => (id, range),
        None => (reference, ""),
    }
}

/// A reference's id and range, if it can be read.
fn parse_ref(reference: &str) -> Option<(&str, VersionReq)> {
    let (id, range) = reference.split_once('@')?;
    Some((id, VersionReq::parse(range).ok()?))
}

/// A mod's version, if it gives one semver can read. A version like `1.2`
/// is taken as `1.2.0`.
pub fn parse_version(text: &str) -> Option<Version> {
    let text = text.trim().trim_start_matches('v');
    Version::parse(text).ok().or_else(|| {
        let parts: Vec<&str> = text.split('.').collect();
        if parts.is_empty() || parts.len() > 3 || parts.iter().any(|p| p.parse::<u64>().is_err()) {
            return None;
        }
        let mut whole = parts.join(".");
        for _ in parts.len()..3 {
            whole.push_str(".0");
        }
        Version::parse(&whole).ok()
    })
}

/// Whether `reference` is to the mod with id `id` and version `version`
/// (any version, if it's not known).
pub fn refers_to(reference: &str, id: &str, version: Option<&Version>) -> bool {
    let Some((ref_id, range)) = parse_ref(reference) else {
        return false;
    };
    ref_id == id && version.is_none_or(|v| range.matches(v))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matches(range: &str, version: &str) -> bool {
        refers_to(
            &format!("A.B@{range}"),
            "A.B",
            Version::parse(version).ok().as_ref(),
        )
    }

    #[test]
    fn ranges_are_cargos() {
        assert!(matches("1.0.0", "1.4.2"));
        assert!(!matches("1.0.0", "2.0.0"));
        assert!(!matches("1.2.0", "1.1.9"));
        assert!(matches("^2.0.0", "2.9.0"));
        assert!(matches(">=1.0.0, <2.0.0", "1.9.9"));
        assert!(matches("1.x", "1.5.0"));
        assert!(matches("*", "0.1.0"));
        // What SMF 3's documentation calls a span is a caret range from a
        // pre-release of 1.2.0.
        assert!(matches("1.2.0-1.3.1", "1.9.0"));
        assert!(!matches("1.2.0-1.3.1", "1.1.0"));
        // npm's own syntax isn't read, so it matches nothing.
        assert!(!matches(">=1.0.0 <2.0.0", "1.5.0"));
        assert!(!matches("1.0.0 || 3.0.0", "3.1.0"));
    }

    #[test]
    fn references() {
        let v = Version::parse("14.0.3").unwrap();
        assert!(refers_to(
            "BurnTheWitch.HeritageUI@14.0.3",
            "BurnTheWitch.HeritageUI",
            Some(&v)
        ));
        assert!(!refers_to(
            "BurnTheWitch.HeritageUI@15.0.0",
            "BurnTheWitch.HeritageUI",
            Some(&v)
        ));
        assert!(!refers_to(
            "Other.Mod@14.0.3",
            "BurnTheWitch.HeritageUI",
            Some(&v)
        ));
        assert!(refers_to(
            "BurnTheWitch.HeritageUI@15.0.0",
            "BurnTheWitch.HeritageUI",
            None
        ));
        assert!(!refers_to(
            "BurnTheWitch.HeritageUI",
            "BurnTheWitch.HeritageUI",
            None
        ));
        assert_eq!(split_ref("A.B@^1.0.0"), ("A.B", "^1.0.0"));
        assert_eq!(parse_version("1.2"), Version::parse("1.2.0").ok());
        assert_eq!(parse_version("v2.0.1"), Version::parse("2.0.1").ok());
        assert_eq!(parse_version("beta"), None);
    }
}
