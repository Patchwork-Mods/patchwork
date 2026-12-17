//! CurseForge's changelogs are HTML, and changelogs are shown as markdown
//! (with raw HTML shown as text), so they're turned into markdown here:
//! paragraphs, line breaks, headings, lists, bold, italics and links. Any
//! other tag is dropped, keeping its text.

/// `html` as markdown.
pub(super) fn to_markdown(html: &str) -> String {
    let mut out = String::new();
    // the links being written, with where each one's text starts
    let mut links: Vec<(usize, Option<String>)> = Vec::new();
    // the lists being written: whether each is numbered, and its count
    let mut lists: Vec<Option<u32>> = Vec::new();
    let mut rest = html;
    while let Some(start) = rest.find('<') {
        text(&mut out, &rest[..start]);
        let Some(end) = rest[start..].find('>') else {
            text(&mut out, &rest[start..]);
            rest = "";
            break;
        };
        let tag = &rest[start + 1..start + end];
        rest = &rest[start + end + 1..];
        let closing = tag.starts_with('/');
        let name: String = tag
            .trim_start_matches('/')
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric())
            .collect::<String>()
            .to_ascii_lowercase();
        match (name.as_str(), closing) {
            ("br", _) => out.push('\n'),
            ("p" | "div" | "tr", _) => block(&mut out),
            ("h1" | "h2" | "h3" | "h4" | "h5" | "h6", false) => {
                block(&mut out);
                out.push_str("### ");
            }
            ("h1" | "h2" | "h3" | "h4" | "h5" | "h6", true) => block(&mut out),
            ("ul", false) => {
                block(&mut out);
                lists.push(None);
            }
            ("ol", false) => {
                block(&mut out);
                lists.push(Some(0));
            }
            ("ul" | "ol", true) => {
                lists.pop();
                block(&mut out);
            }
            ("li", false) => {
                line(&mut out);
                let depth = lists.len().saturating_sub(1);
                out.push_str(&"  ".repeat(depth));
                match lists.last_mut() {
                    Some(Some(n)) => {
                        *n += 1;
                        out.push_str(&format!("{n}. "));
                    }
                    _ => out.push_str("- "),
                }
            }
            ("li", true) => line(&mut out),
            ("strong" | "b", _) => out.push_str("**"),
            ("em" | "i", _) => out.push('*'),
            ("a", false) => {
                links.push((out.len(), attribute(tag, "href")));
            }
            ("a", true) => {
                if let Some((from, Some(href))) = links.pop() {
                    let label = out[from..].trim().to_owned();
                    out.truncate(from);
                    match label.is_empty() {
                        true => out.push_str(&href),
                        false => out.push_str(&format!("[{label}]({href})")),
                    }
                }
            }
            _ => {}
        }
    }
    text(&mut out, rest);
    // no more than one blank line in a row, and none at either end
    let mut tidy = String::new();
    let mut blank = 0;
    for l in out.lines().map(str::trim_end) {
        if l.trim().is_empty() {
            blank += 1;
            continue;
        }
        if !tidy.is_empty() {
            tidy.push_str(if blank > 0 { "\n\n" } else { "\n" });
        }
        blank = 0;
        tidy.push_str(l);
    }
    tidy
}

/// Adds the text between tags, with whitespace run together as HTML
/// would show it and markdown's own characters left as they are.
fn text(out: &mut String, raw: &str) {
    let decoded = unescape(raw);
    let mut words = decoded.split_whitespace().peekable();
    if words.peek().is_none() {
        if !decoded.is_empty() && !out.ends_with([' ', '\n']) && !out.is_empty() {
            out.push(' ');
        }
        return;
    }
    if decoded.starts_with(char::is_whitespace) && !out.ends_with([' ', '\n']) && !out.is_empty() {
        out.push(' ');
    }
    let joined = words.collect::<Vec<_>>().join(" ");
    out.push_str(&joined);
    if decoded.ends_with(char::is_whitespace) {
        out.push(' ');
    }
}

/// Starts a new line, unless one has just started.
fn line(out: &mut String) {
    trim_spaces(out);
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
}

/// Starts a new paragraph.
fn block(out: &mut String) {
    trim_spaces(out);
    if !out.is_empty() && !out.ends_with("\n\n") {
        out.push_str(if out.ends_with('\n') { "\n" } else { "\n\n" });
    }
}

fn trim_spaces(out: &mut String) {
    while out.ends_with(' ') {
        out.pop();
    }
}

/// The value of attribute `name` in a tag, like `href` in `a href="..."`.
fn attribute(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let at = lower.find(&format!("{name}="))? + name.len() + 1;
    let rest = &tag[at..];
    let value = match rest.chars().next()? {
        q @ ('"' | '\'') => rest[1..].split(q).next()?,
        _ => rest.split([' ', '>']).next()?,
    };
    Some(unescape(value)).filter(|v| v.starts_with("http://") || v.starts_with("https://"))
}

/// Decodes the entities HTML text is likely to have.
fn unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.to_owned();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let Some(end) = rest[..rest.len().min(12)].find(';') else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let entity = &rest[1..end];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            _ => entity.strip_prefix('#').and_then(|n| {
                let code = match n.strip_prefix(['x', 'X']) {
                    Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                    None => n.parse().ok()?,
                };
                char::from_u32(code)
            }),
        };
        match decoded {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}
