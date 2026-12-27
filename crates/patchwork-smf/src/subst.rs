//! SMF 3's content file substitution: `#{option:id}` and
//! `#{option-raw:id}` in a mod's text files become the option's value (see
//! [`crate::manifest3::Resolved::values`]). The raw form is always the
//! value's text. The other drops the quotes around itself when it's the
//! whole of a string and the value isn't one, so `"#{option:n}"` becomes a
//! JSON number, boolean or the like.
//!
//! Strings go in as they are, unescaped, as SMF 3's docs say values are
//! replaced "directly". Scripts' (`#{script:…}`) and enum variants'
//! (`#{enum:…}`) need scripts and `enums`, which patchwork doesn't have
//! yet, so they're errors.

use serde_json::{Map, Value};

/// `text` with the substitutions in it made, or `None` if it has none.
pub fn substitute(text: &str, values: &Map<String, Value>) -> Result<Option<String>, String> {
    if !text.contains("#{") {
        return Ok(None);
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let mut changed = false;
    while let Some(at) = rest.find("#{") {
        let Some(len) = rest[at..].find('}') else {
            break;
        };
        let inner = &rest[at + 2..at + len];
        let after = &rest[at + len + 1..];
        let Some((kind, name)) = inner.split_once(':') else {
            out.push_str(&rest[..at + 2]);
            rest = &rest[at + 2..];
            continue;
        };
        let value = match kind {
            "option" | "option-raw" => values
                .get(name)
                .ok_or_else(|| format!("`#{{{inner}}}` names an option the mod hasn't got"))?,
            "script" | "script-raw" | "enum" | "enum-raw" => {
                let kind = kind.trim_end_matches("-raw");
                return Err(format!(
                    "it has `#{{{kind}…}}` substitutions, which patchwork can't deploy yet"
                ));
            }
            // Not a substitution.
            _ => {
                out.push_str(&rest[..at + 2]);
                rest = &rest[at + 2..];
                continue;
            }
        };
        let before = &rest[..at];
        let quoted = kind == "option"
            && !value.is_string()
            && before.ends_with('"')
            && after.starts_with('"');
        if quoted {
            out.push_str(&before[..before.len() - 1]);
            out.push_str(&text_of(value));
            rest = &after[1..];
        } else {
            out.push_str(before);
            match value {
                Value::String(s) => out.push_str(s),
                other => out.push_str(&text_of(other)),
            }
            rest = after;
        }
        changed = true;
    }
    out.push_str(rest);
    Ok(changed.then_some(out))
}

/// A value as JSON. Number options are kept as floats, but a whole number
/// is written as one (`3`, not `3.0`), so it fits where integers go too.
fn text_of(value: &Value) -> String {
    match value.as_f64() {
        Some(n) if value.is_f64() && n.fract() == 0.0 && n.abs() < 9.0e15 => (n as i64).to_string(),
        _ => value.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn values() -> Map<String, Value> {
        let Value::Object(map) = json!({
            "n": 5, "on": true, "name": "Agent 47", "tint": "#ff0000", "pick": { "a": 1 },
            "f": 2.0, "half": 0.5,
        }) else {
            unreachable!()
        };
        map
    }

    #[test]
    fn options_are_substituted_as_the_docs_show() {
        let text = r##"{
            "something": "#{option:n}",
            "something2": "bla #{option:n} bla",
            "something3": "#{option-raw:n}",
            "on": "#{option:on}", "name": "#{option:name}", "tint": "#{option:tint}",
            "pick": "#{option:pick}"
        }"##;
        let out: Value =
            serde_json::from_str(&substitute(text, &values()).unwrap().unwrap()).unwrap();
        assert_eq!(
            out,
            json!({
                "something": 5, "something2": "bla 5 bla", "something3": "5",
                "on": true, "name": "Agent 47", "tint": "#ff0000", "pick": { "a": 1 },
            })
        );
    }

    #[test]
    fn whole_numbers_are_written_as_integers() {
        let out = substitute(
            r##"["#{option:f}", "#{option:half}", "x#{option-raw:f}"]"##,
            &values(),
        );
        assert_eq!(out.unwrap().as_deref(), Some(r#"[2, 0.5, "x2"]"#));
    }

    #[test]
    fn other_text_is_left_alone() {
        assert_eq!(substitute("no braces", &values()).unwrap(), None);
        assert_eq!(substitute("#{nothing} #{x:y} #{", &values()).unwrap(), None);
        assert_eq!(
            substitute("#{x:y}#{option-raw:n}", &values())
                .unwrap()
                .as_deref(),
            Some("#{x:y}5")
        );
    }

    #[test]
    fn what_cant_be_substituted_is_an_error() {
        let e = substitute("#{option:missing}", &values()).unwrap_err();
        assert!(e.contains("`#{option:missing}` names an option"), "{e}");
        let e = substitute("#{script-raw:x}", &values()).unwrap_err();
        assert!(e.contains("`#{script…}` substitutions"), "{e}");
        let e = substitute("#{enum:E:Mod:V}", &values()).unwrap_err();
        assert!(e.contains("`#{enum…}` substitutions"), "{e}");
    }
}
