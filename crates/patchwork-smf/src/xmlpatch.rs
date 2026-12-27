//! SMF 3's `.xmlb.patch.xml`: an XML patch (RFC 5261, in the namespace
//! RFC 7351 registers) to an XMLB resource, which is XML text. The root
//! element's `target` attribute names the resource, and its `add`,
//! `replace` and `remove` children are applied in order.
//!
//! Selectors are the XPath subset RFC 5261 defines, plus `//`: steps
//! from the document node of `*`, `name` or `prefix:name` (unprefixed
//! names are in the patch's default namespace, as the RFC says), `text()`,
//! `comment()`, `processing-instruction(['target'])` and `node()`, each
//! with predicates `[n]`, `[last()]`, `[@attr='v']`, `[name='v']`,
//! `[text()='v']` or `[.='v']`; a last step of `@attr` or `namespace::p`;
//! and `id('v')` (an `xml:id` or `id` attribute) to start from. SMF itself
//! takes any XPath; patches written for it with more than this fail here
//! with an error saying so.
//!
//! The patched document keeps everything before its root element as it
//! was. The rest is written out again, so the content is the same but
//! the spelling may not be: attributes all in double quotes, CDATA as
//! escaped text, namespace declarations before attributes.

use std::fmt::Write as _;

/// The runtime ID (as written) a patch's root element names as its target.
pub fn target(patch: &str) -> Result<String, String> {
    let doc = parse(patch)?;
    doc.root_element()
        .attribute("target")
        .map(str::to_owned)
        .ok_or_else(|| "the patch has no `target` attribute on its root element".to_owned())
}

/// Applies `patch` to the XML document `target`.
pub fn apply(target: &str, patch: &str) -> Result<String, String> {
    let mut doc = Document::parse(target).map_err(|e| format!("the XML to patch: {e}"))?;
    let patch_doc = parse(patch)?;
    let root = patch_doc.root_element();
    let operations: Vec<_> = if is_operation(root) {
        vec![root]
    } else {
        root.children().filter(|n| n.is_element()).collect()
    };
    for (i, op) in operations.into_iter().enumerate() {
        if !is_operation(op) {
            continue;
        }
        let name = op.tag_name().name();
        let sel = op.attribute("sel").unwrap_or_default();
        apply_one(&mut doc, op)
            .map_err(|e| format!("operation {} (<{name} sel=\"{sel}\">): {e}", i + 1))?;
    }
    Ok(doc.write())
}

fn parse(text: &str) -> Result<roxmltree::Document<'_>, String> {
    roxmltree::Document::parse(text.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())
}

fn is_operation(node: roxmltree::Node) -> bool {
    matches!(node.tag_name().name(), "add" | "replace" | "remove")
}

// The document, as a tree that can be changed.

#[derive(Debug, Clone, PartialEq)]
enum Node {
    Element(Element),
    Text(String),
    Comment(String),
    Pi(String, Option<String>),
}

#[derive(Debug, Clone, PartialEq)]
struct Element {
    name: Name,
    /// Namespaces declared here: prefix (`None` for the default) and URI.
    declared: Vec<(Option<String>, String)>,
    attributes: Vec<(Name, String)>,
    children: Vec<Node>,
}

#[derive(Debug, Clone, PartialEq)]
struct Name {
    prefix: Option<String>,
    local: String,
    namespace: Option<String>,
}

impl Name {
    fn qualified(&self) -> String {
        match &self.prefix {
            Some(p) => format!("{p}:{}", self.local),
            None => self.local.clone(),
        }
    }
}

struct Document {
    /// Everything before the first node: the declaration, a doctype.
    prolog: String,
    nodes: Vec<Node>,
}

impl Document {
    fn parse(text: &str) -> Result<Self, String> {
        let text = text.trim_start_matches('\u{feff}');
        let doc = roxmltree::Document::parse_with_options(
            text,
            roxmltree::ParsingOptions {
                allow_dtd: true,
                ..Default::default()
            },
        )
        .map_err(|e| e.to_string())?;
        let root = doc.root();
        let start = root.first_child().map_or(0, |n| n.range().start);
        Ok(Self {
            prolog: text[..start].to_owned(),
            nodes: root.children().filter_map(|n| convert(n, text)).collect(),
        })
    }

    fn write(&self) -> String {
        let mut out = self.prolog.clone();
        for (i, node) in self.nodes.iter().enumerate() {
            if i > 0 && !matches!(node, Node::Text(_)) {
                out.push('\n');
            }
            write_node(node, &mut out);
        }
        out
    }

    /// The children of the node at `path` (the document's own at `[]`).
    fn children(&self, path: &[usize]) -> Option<&Vec<Node>> {
        let mut nodes = &self.nodes;
        for &i in path {
            match nodes.get(i)? {
                Node::Element(e) => nodes = &e.children,
                _ => return None,
            }
        }
        Some(nodes)
    }

    fn children_mut(&mut self, path: &[usize]) -> Option<&mut Vec<Node>> {
        let mut nodes = &mut self.nodes;
        for &i in path {
            match nodes.get_mut(i)? {
                Node::Element(e) => nodes = &mut e.children,
                _ => return None,
            }
        }
        Some(nodes)
    }

    fn node(&self, path: &[usize]) -> Option<&Node> {
        let (last, parent) = path.split_last()?;
        self.children(parent)?.get(*last)
    }

    fn element_mut(&mut self, path: &[usize]) -> Option<&mut Element> {
        let (last, parent) = path.split_last()?;
        match self.children_mut(parent)?.get_mut(*last)? {
            Node::Element(e) => Some(e),
            _ => None,
        }
    }

    /// The namespaces in scope inside the node at `path`, innermost last.
    fn scope(&self, path: &[usize]) -> Vec<(Option<String>, String)> {
        let mut scope = Vec::new();
        let mut nodes = &self.nodes;
        for &i in path {
            if let Some(Node::Element(e)) = nodes.get(i) {
                scope.extend(e.declared.iter().cloned());
                nodes = &e.children;
            }
        }
        scope
    }
}

/// A node of roxmltree's as one of ours. `text` is the source, for the
/// prefixes roxmltree doesn't keep.
fn convert(node: roxmltree::Node, text: &str) -> Option<Node> {
    Some(match node.node_type() {
        roxmltree::NodeType::Element => Node::Element(convert_element(node, text)),
        roxmltree::NodeType::Text => Node::Text(node.text()?.to_owned()),
        roxmltree::NodeType::Comment => Node::Comment(node.text()?.to_owned()),
        roxmltree::NodeType::PI => {
            let pi = node.pi()?;
            Node::Pi(pi.target.to_owned(), pi.value.map(str::to_owned))
        }
        roxmltree::NodeType::Root => return None,
    })
}

fn convert_element(node: roxmltree::Node, text: &str) -> Element {
    let start = &text[node.range().start + 1..];
    let end = start
        .find(|c: char| c.is_whitespace() || c == '>' || c == '/')
        .unwrap_or(start.len());
    let qname = &start[..end];
    let inherited: Vec<_> = node
        .parent_element()
        .map(|p| p.namespaces().map(|n| (n.name(), n.uri())).collect())
        .unwrap_or_default();
    let declared = node
        .namespaces()
        .filter(|n| !inherited.contains(&(n.name(), n.uri())))
        // `xml` is always there and never declared.
        .filter(|n| n.name() != Some("xml"))
        .map(|n| (n.name().map(str::to_owned), n.uri().to_owned()))
        .collect();
    Element {
        name: Name {
            prefix: qname.split_once(':').map(|(p, _)| p.to_owned()),
            local: node.tag_name().name().to_owned(),
            namespace: node.tag_name().namespace().map(str::to_owned),
        },
        declared,
        attributes: node
            .attributes()
            .map(|a| {
                let qname = &text[a.range_qname()];
                let name = Name {
                    prefix: qname.split_once(':').map(|(p, _)| p.to_owned()),
                    local: a.name().to_owned(),
                    namespace: a.namespace().map(str::to_owned),
                };
                (name, a.value().to_owned())
            })
            .collect(),
        children: node.children().filter_map(|n| convert(n, text)).collect(),
    }
}

fn write_node(node: &Node, out: &mut String) {
    match node {
        Node::Text(t) => escape(t, false, out),
        Node::Comment(c) => {
            let _ = write!(out, "<!--{c}-->");
        }
        Node::Pi(target, value) => match value {
            Some(v) => {
                let _ = write!(out, "<?{target} {v}?>");
            }
            None => {
                let _ = write!(out, "<?{target}?>");
            }
        },
        Node::Element(e) => {
            let name = e.name.qualified();
            out.push('<');
            out.push_str(&name);
            for (prefix, uri) in &e.declared {
                match prefix {
                    Some(p) => {
                        let _ = write!(out, " xmlns:{p}=\"");
                    }
                    None => out.push_str(" xmlns=\""),
                }
                escape(uri, true, out);
                out.push('"');
            }
            for (attr, value) in &e.attributes {
                let _ = write!(out, " {}=\"", attr.qualified());
                escape(value, true, out);
                out.push('"');
            }
            if e.children.is_empty() {
                out.push_str("/>");
                return;
            }
            out.push('>');
            for child in &e.children {
                write_node(child, out);
            }
            let _ = write!(out, "</{name}>");
        }
    }
}

fn escape(s: &str, attribute: bool, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' if attribute => out.push_str("&quot;"),
            '\t' if attribute => out.push_str("&#9;"),
            '\n' if attribute => out.push_str("&#10;"),
            '\r' => out.push_str("&#13;"),
            c => out.push(c),
        }
    }
}

/// Joins text nodes that end up next to each other.
fn merge_text(nodes: &mut Vec<Node>) {
    let mut merged: Vec<Node> = Vec::with_capacity(nodes.len());
    for node in nodes.drain(..) {
        match (merged.last_mut(), node) {
            (Some(Node::Text(a)), Node::Text(b)) => a.push_str(&b),
            (_, Node::Text(t)) if t.is_empty() => {}
            (_, node) => merged.push(node),
        }
    }
    *nodes = merged;
}

// Selectors.

/// What a selector picked.
#[derive(Debug, Clone, PartialEq)]
enum Selected {
    /// The node at this path.
    Node(Vec<usize>),
    /// The `n`th attribute of the element at this path.
    Attribute(Vec<usize>, usize),
    /// The declaration of a prefix on the element at this path.
    Namespace(Vec<usize>, String),
}

#[derive(Debug)]
enum Test {
    /// An element, by name: namespace URI and local name, `None` for `*`.
    Element(Option<(Option<String>, String)>),
    Text,
    Comment,
    Pi(Option<String>),
    Node,
}

#[derive(Debug)]
enum Predicate {
    Position(usize),
    Last,
    /// An attribute (namespace, local name) or a child element (`false`)
    /// whose value is this.
    Equals {
        attribute: bool,
        name: (Option<String>, String),
        value: String,
    },
    /// The node's own text (`.` or `text()`) is this.
    TextEquals(String),
}

/// The patch's namespaces in scope at an operation, for its selector's
/// prefixes and for the names in what it adds.
struct PatchScope<'a, 'i> {
    op: roxmltree::Node<'a, 'i>,
}

impl PatchScope<'_, '_> {
    /// The namespace and local name a qualified name in a selector means.
    /// Unprefixed element names are in the patch's default namespace.
    fn resolve(&self, qname: &str, element: bool) -> Result<(Option<String>, String), String> {
        match qname.split_once(':') {
            Some((prefix, local)) => {
                let uri = self
                    .op
                    .lookup_namespace_uri(Some(prefix))
                    .ok_or_else(|| format!("the prefix `{prefix}` isn't declared in the patch"))?;
                Ok((Some(uri.to_owned()), local.to_owned()))
            }
            None if element => Ok((
                self.op.default_namespace().map(str::to_owned),
                qname.to_owned(),
            )),
            None => Ok((None, qname.to_owned())),
        }
    }
}

fn select(doc: &Document, sel: &str, scope: &PatchScope) -> Result<Selected, String> {
    let unsupported = || format!("`{sel}` isn't a selector patchwork can follow (see RFC 5261)");
    let mut rest = sel.trim();
    let mut contexts: Vec<Vec<usize>> = vec![Vec::new()];
    if let Some(after) = rest.strip_prefix("id(") {
        let (value, after) = literal(after).ok_or_else(unsupported)?;
        let after = after.strip_prefix(')').ok_or_else(unsupported)?;
        let found =
            find_id(doc, &[], &value).ok_or_else(|| format!("nothing has the id `{value}`"))?;
        contexts = vec![found];
        rest = after;
        if rest.is_empty() {
            return Ok(Selected::Node(contexts.remove(0)));
        }
    }
    let mut first = true;
    loop {
        let descendants = if let Some(r) = rest.strip_prefix("//") {
            rest = r;
            true
        } else if let Some(r) = rest.strip_prefix('/') {
            rest = r;
            false
        } else if first {
            false
        } else {
            return Err(unsupported());
        };
        first = false;
        if descendants {
            contexts = contexts
                .iter()
                .flat_map(|c| self_and_descendants(doc, c))
                .collect();
        }
        // The last step can pick an attribute or a namespace declaration.
        if let Some(r) = rest.strip_prefix('@') {
            let name = scope.resolve(r, false)?;
            let found: Vec<_> = contexts
                .iter()
                .filter_map(|c| match doc.node(c) {
                    Some(Node::Element(e)) => e
                        .attributes
                        .iter()
                        .position(|(a, _)| matches(a, &name))
                        .map(|i| Selected::Attribute(c.clone(), i)),
                    _ => None,
                })
                .collect();
            return one(found, sel);
        }
        if let Some(prefix) = rest.strip_prefix("namespace::") {
            let found: Vec<_> = contexts
                .iter()
                .filter(|c| match doc.node(c) {
                    Some(Node::Element(e)) => {
                        e.declared.iter().any(|(p, _)| p.as_deref() == Some(prefix))
                    }
                    _ => false,
                })
                .map(|c| Selected::Namespace(c.clone(), prefix.to_owned()))
                .collect();
            return one(found, sel);
        }
        let (test, after) = parse_test(rest, scope).ok_or_else(unsupported)?;
        let mut predicates = Vec::new();
        rest = after;
        while let Some(after) = rest.strip_prefix('[') {
            let (predicate, after) = parse_predicate(after, scope).ok_or_else(unsupported)?;
            predicates.push(predicate?);
            rest = after;
        }
        let mut next = Vec::new();
        for context in &contexts {
            let Some(children) = doc.children(context) else {
                continue;
            };
            let mut picked: Vec<usize> = (0..children.len())
                .filter(|&i| test_matches(&test, &children[i]))
                .collect();
            for predicate in &predicates {
                picked = filter(predicate, &picked, children);
            }
            next.extend(picked.into_iter().map(|i| {
                let mut path = context.clone();
                path.push(i);
                path
            }));
        }
        contexts = next;
        if rest.is_empty() {
            break;
        }
    }
    one(contexts.into_iter().map(Selected::Node).collect(), sel)
}

fn one(mut found: Vec<Selected>, sel: &str) -> Result<Selected, String> {
    match found.len() {
        1 => Ok(found.remove(0)),
        0 => Err(format!("`{sel}` matches nothing")),
        n => Err(format!("`{sel}` matches {n} nodes, not one")),
    }
}

fn self_and_descendants(doc: &Document, path: &[usize]) -> Vec<Vec<usize>> {
    let mut out = vec![path.to_vec()];
    if let Some(children) = doc.children(path) {
        for (i, child) in children.iter().enumerate() {
            if matches!(child, Node::Element(_)) {
                let mut p = path.to_vec();
                p.push(i);
                out.extend(self_and_descendants(doc, &p));
            }
        }
    }
    out
}

fn find_id(doc: &Document, path: &[usize], id: &str) -> Option<Vec<usize>> {
    for (i, child) in doc.children(path)?.iter().enumerate() {
        if let Node::Element(e) = child {
            let mut p = path.to_vec();
            p.push(i);
            let has = e.attributes.iter().any(|(a, v)| {
                v == id
                    && a.local == "id"
                    && (a.namespace.is_none()
                        || a.namespace.as_deref() == Some("http://www.w3.org/XML/1998/namespace"))
            });
            if has {
                return Some(p);
            }
            if let Some(found) = find_id(doc, &p, id) {
                return Some(found);
            }
        }
    }
    None
}

fn matches(name: &Name, wanted: &(Option<String>, String)) -> bool {
    name.namespace == wanted.0 && name.local == wanted.1
}

fn test_matches(test: &Test, node: &Node) -> bool {
    match (test, node) {
        (Test::Element(None), Node::Element(_)) => true,
        (Test::Element(Some(name)), Node::Element(e)) => matches(&e.name, name),
        (Test::Text, Node::Text(_)) | (Test::Comment, Node::Comment(_)) => true,
        (Test::Pi(None), Node::Pi(..)) => true,
        (Test::Pi(Some(t)), Node::Pi(target, _)) => t == target,
        (Test::Node, _) => true,
        _ => false,
    }
}

fn filter(predicate: &Predicate, picked: &[usize], nodes: &[Node]) -> Vec<usize> {
    match predicate {
        Predicate::Position(n) => picked.get(n.wrapping_sub(1)).copied().into_iter().collect(),
        Predicate::Last => picked.last().copied().into_iter().collect(),
        Predicate::Equals {
            attribute,
            name,
            value,
        } => picked
            .iter()
            .copied()
            .filter(|&i| {
                let Node::Element(e) = &nodes[i] else {
                    return false;
                };
                if *attribute {
                    e.attributes
                        .iter()
                        .any(|(a, v)| matches(a, name) && v == value)
                } else {
                    e.children.iter().any(|c| match c {
                        Node::Element(child) => {
                            matches(&child.name, name) && string_value(c) == *value
                        }
                        _ => false,
                    })
                }
            })
            .collect(),
        Predicate::TextEquals(value) => picked
            .iter()
            .copied()
            .filter(|&i| string_value(&nodes[i]) == *value)
            .collect(),
    }
}

/// XPath's string value: an element's text, all the way down.
fn string_value(node: &Node) -> String {
    match node {
        Node::Text(t) | Node::Comment(t) => t.clone(),
        Node::Pi(_, v) => v.clone().unwrap_or_default(),
        Node::Element(e) => e
            .children
            .iter()
            .filter(|c| !matches!(c, Node::Comment(_) | Node::Pi(..)))
            .map(string_value)
            .collect(),
    }
}

fn parse_test<'s>(s: &'s str, scope: &PatchScope) -> Option<(Test, &'s str)> {
    for (keyword, test) in [
        ("text()", Test::Text),
        ("comment()", Test::Comment),
        ("node()", Test::Node),
    ] {
        if let Some(rest) = s.strip_prefix(keyword) {
            return Some((test, rest));
        }
    }
    if let Some(rest) = s.strip_prefix("processing-instruction(") {
        if let Some(rest) = rest.strip_prefix(')') {
            return Some((Test::Pi(None), rest));
        }
        let (target, rest) = literal(rest)?;
        return Some((Test::Pi(Some(target)), rest.strip_prefix(')')?));
    }
    if let Some(rest) = s.strip_prefix('*') {
        return Some((Test::Element(None), rest));
    }
    let end = s.find(['/', '[']).unwrap_or(s.len());
    let qname = &s[..end];
    if qname.is_empty()
        || !qname
            .chars()
            .all(|c| c.is_alphanumeric() || "_-.:".contains(c))
    {
        return None;
    }
    let name = scope.resolve(qname, true).ok()?;
    Some((Test::Element(Some(name)), &s[end..]))
}

/// A predicate, after its `[`, up to and past its `]`.
fn parse_predicate<'s>(
    s: &'s str,
    scope: &PatchScope,
) -> Option<(Result<Predicate, String>, &'s str)> {
    let s = s.trim_start();
    if let Some(rest) = s.strip_prefix("last()") {
        return Some((Ok(Predicate::Last), rest.trim_start().strip_prefix(']')?));
    }
    let digits = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
    if digits > 0 {
        let n = s[..digits].parse().ok()?;
        return Some((
            Ok(Predicate::Position(n)),
            s[digits..].trim_start().strip_prefix(']')?,
        ));
    }
    let eq = s.find('=')?;
    let lhs = s[..eq].trim();
    let (value, rest) = literal(s[eq + 1..].trim_start())?;
    let rest = rest.trim_start().strip_prefix(']')?;
    let predicate = if lhs == "." || lhs == "text()" {
        Ok(Predicate::TextEquals(value))
    } else if let Some(attr) = lhs.strip_prefix('@') {
        scope.resolve(attr, false).map(|name| Predicate::Equals {
            attribute: true,
            name,
            value,
        })
    } else {
        scope.resolve(lhs, true).map(|name| Predicate::Equals {
            attribute: false,
            name,
            value,
        })
    };
    Some((predicate, rest))
}

/// A quoted string, and what's after it.
fn literal(s: &str) -> Option<(String, &str)> {
    let quote = s.chars().next().filter(|c| *c == '\'' || *c == '"')?;
    let end = s[1..].find(quote)? + 1;
    Some((s[1..end].to_owned(), &s[end + 1..]))
}

// Operations.

fn apply_one(doc: &mut Document, op: roxmltree::Node) -> Result<(), String> {
    let kind = op.tag_name().name();
    for attr in op.attributes() {
        let allowed: &[&str] = match kind {
            "add" => &["sel", "type", "pos"],
            "replace" => &["sel"],
            _ => &["sel", "ws"],
        };
        if attr.namespace().is_none() && !allowed.contains(&attr.name()) {
            return Err(format!("`{}` isn't allowed on <{kind}>", attr.name()));
        }
    }
    let sel = op.attribute("sel").ok_or("it has no `sel` attribute")?;
    let scope = PatchScope { op };
    let target = select(doc, sel, &scope)?;
    match kind {
        "add" => add(doc, op, &scope, target),
        "replace" => replace(doc, op, &scope, target),
        _ => remove(doc, op, target),
    }
}

/// An operation's content when it has to be text.
fn text_content(op: roxmltree::Node) -> Result<String, String> {
    let mut text = String::new();
    for child in op.children() {
        match child.node_type() {
            roxmltree::NodeType::Text => text.push_str(child.text().unwrap_or_default()),
            roxmltree::NodeType::Comment => {}
            _ => return Err("its content has to be text".to_owned()),
        }
    }
    Ok(text)
}

/// An operation's content as nodes to put in the document at `parent`,
/// with namespace declarations added where the document doesn't already
/// have what they use.
fn node_content(doc: &Document, op: roxmltree::Node, parent: &[usize]) -> Vec<Node> {
    let source = op.document().input_text();
    let scope = doc.scope(parent);
    op.children()
        .filter_map(|c| convert(c, source))
        .map(|mut node| {
            if let Node::Element(e) = &mut node {
                fix_namespaces(e, &scope);
            }
            node
        })
        .collect()
}

/// Makes `e`'s names mean in `scope` what they meant in the patch: a
/// name keeps its prefix if that's bound to its namespace, else takes one
/// the document has for it, else its namespace is declared.
fn fix_namespaces(e: &mut Element, scope: &[(Option<String>, String)]) {
    let mut scope = scope.to_vec();
    scope.extend(e.declared.iter().cloned());
    let mut needed = Vec::new();
    needed.extend(fix_name(&mut e.name, &scope, false));
    for (attr, _) in &mut e.attributes {
        needed.extend(fix_name(attr, &scope, true));
    }
    for declaration in needed {
        if !e.declared.contains(&declaration) {
            e.declared.push(declaration.clone());
            scope.push(declaration);
        }
    }
    for child in &mut e.children {
        if let Node::Element(c) = child {
            fix_namespaces(c, &scope);
        }
    }
}

/// What `name` needs declared to mean the same in `scope`, if anything.
fn fix_name(
    name: &mut Name,
    scope: &[(Option<String>, String)],
    attribute: bool,
) -> Option<(Option<String>, String)> {
    let lookup = |prefix: &Option<String>| {
        scope
            .iter()
            .rev()
            .find(|(p, _)| p == prefix)
            .map(|(_, u)| u.as_str())
            .filter(|u| !u.is_empty())
    };
    let Some(uri) = &name.namespace else {
        // An unprefixed element in no namespace, where there's a default.
        let undeclare = !attribute && name.prefix.is_none() && lookup(&None).is_some();
        return undeclare.then(|| (None, String::new()));
    };
    if name.prefix.as_deref() == Some("xml") || lookup(&name.prefix) == Some(uri.as_str()) {
        return None;
    }
    let known = scope
        .iter()
        .rev()
        .map(|(p, _)| p)
        .find(|p| (p.is_some() || !attribute) && lookup(p) == Some(uri.as_str()));
    match known {
        Some(prefix) => {
            name.prefix = prefix.clone();
            None
        }
        None => Some((name.prefix.clone(), uri.clone())),
    }
}

fn add(
    doc: &mut Document,
    op: roxmltree::Node,
    scope: &PatchScope,
    target: Selected,
) -> Result<(), String> {
    let Selected::Node(path) = target else {
        return Err("only an element or other node can be added to".to_owned());
    };
    if let Some(kind) = op.attribute("type") {
        if !matches!(doc.node(&path), Some(Node::Element(_))) {
            return Err("attributes and namespaces can only be added to an element".to_owned());
        }
        let value = text_content(op)?;
        if let Some(prefix) = kind.strip_prefix("namespace::") {
            let element = doc.element_mut(&path).ok_or("the target vanished")?;
            element
                .declared
                .retain(|(p, _)| p.as_deref() != Some(prefix));
            element.declared.push((Some(prefix.to_owned()), value));
            return Ok(());
        }
        let qname = kind
            .strip_prefix('@')
            .ok_or_else(|| format!("`type=\"{kind}\"` isn't `@name` or `namespace::prefix`"))?;
        let (namespace, local) = scope.resolve(qname, false)?;
        let mut name = Name {
            prefix: qname.split_once(':').map(|(p, _)| p.to_owned()),
            local,
            namespace,
        };
        let in_scope = doc.scope(&path);
        let element = doc.element_mut(&path).ok_or("the target vanished")?;
        if let Some(uri) = &name.namespace {
            // Use the document's prefix for it if it has one.
            let known = in_scope.iter().rev().find(|(p, u)| p.is_some() && u == uri);
            match known {
                Some((p, _)) => name.prefix = p.clone(),
                None => element.declared.push((name.prefix.clone(), uri.clone())),
            }
        }
        element
            .attributes
            .retain(|(a, _)| !(a.namespace == name.namespace && a.local == name.local));
        element.attributes.push((name, value));
        return Ok(());
    }
    let pos = op.attribute("pos").unwrap_or("append");
    let (last, parent) = path.split_last().ok_or("the target vanished")?;
    let (parent, at) = match pos {
        "append" | "prepend" => {
            if !matches!(doc.node(&path), Some(Node::Element(_))) {
                return Err(format!("`pos=\"{pos}\"` needs an element to add into"));
            }
            let len = doc.children(&path).map_or(0, Vec::len);
            (path.clone(), if pos == "append" { len } else { 0 })
        }
        "before" => (parent.to_vec(), *last),
        "after" => (parent.to_vec(), last + 1),
        other => {
            return Err(format!(
                "`pos=\"{other}\"` isn't before, after, prepend or append"
            ));
        }
    };
    let nodes = node_content(doc, op, &parent);
    if parent.is_empty() && nodes.iter().any(|n| matches!(n, Node::Element(_))) {
        return Err("the document can only have one root element".to_owned());
    }
    let children = doc.children_mut(&parent).ok_or("the target vanished")?;
    children.splice(at..at, nodes);
    merge_text(children);
    Ok(())
}

fn replace(
    doc: &mut Document,
    op: roxmltree::Node,
    _scope: &PatchScope,
    target: Selected,
) -> Result<(), String> {
    match target {
        Selected::Attribute(path, i) => {
            let value = text_content(op)?;
            let element = doc.element_mut(&path).ok_or("the target vanished")?;
            element.attributes[i].1 = value;
            Ok(())
        }
        Selected::Namespace(path, prefix) => {
            let value = text_content(op)?;
            let element = doc.element_mut(&path).ok_or("the target vanished")?;
            for (p, uri) in &mut element.declared {
                if p.as_deref() == Some(prefix.as_str()) {
                    *uri = value.clone();
                }
            }
            Ok(())
        }
        Selected::Node(path) => {
            let (last, parent) = path.split_last().ok_or("the target vanished")?;
            let current = doc.node(&path).ok_or("the target vanished")?;
            let replacement = if let Node::Text(_) = current {
                let text = text_content(op)?;
                vec![Node::Text(text)]
            } else {
                let mut nodes = node_content(doc, op, parent);
                nodes.retain(|n| !matches!(n, Node::Text(t) if t.trim().is_empty()));
                let same_kind = matches!(
                    (current, nodes.as_slice()),
                    (Node::Element(_), [Node::Element(_)])
                        | (Node::Comment(_), [Node::Comment(_)])
                        | (Node::Pi(..), [Node::Pi(..)])
                );
                if !same_kind {
                    return Err("a node has to be replaced by one node of its own kind".to_owned());
                }
                nodes
            };
            let children = doc.children_mut(parent).ok_or("the target vanished")?;
            children.splice(*last..=*last, replacement);
            merge_text(children);
            Ok(())
        }
    }
}

fn remove(doc: &mut Document, op: roxmltree::Node, target: Selected) -> Result<(), String> {
    let ws = op.attribute("ws");
    match target {
        Selected::Attribute(path, i) => {
            if ws.is_some() {
                return Err("`ws` is only for removing nodes".to_owned());
            }
            let element = doc.element_mut(&path).ok_or("the target vanished")?;
            element.attributes.remove(i);
            Ok(())
        }
        Selected::Namespace(path, prefix) => {
            if ws.is_some() {
                return Err("`ws` is only for removing nodes".to_owned());
            }
            let element = doc.element_mut(&path).ok_or("the target vanished")?;
            element
                .declared
                .retain(|(p, _)| p.as_deref() != Some(prefix.as_str()));
            Ok(())
        }
        Selected::Node(path) => {
            let (last, parent) = path.split_last().ok_or("the target vanished")?;
            let (mut first, mut end) = (*last, last + 1);
            if parent.is_empty() && matches!(doc.node(&path), Some(Node::Element(_))) {
                return Err("the root element can't be removed".to_owned());
            }
            let children = doc.children_mut(parent).ok_or("the target vanished")?;
            let blank = |n: Option<&Node>| matches!(n, Some(Node::Text(t)) if t.trim().is_empty());
            if let Some(ws) = ws {
                if matches!(children[*last], Node::Text(_)) {
                    return Err("`ws` is only for removing nodes other than text".to_owned());
                }
                let before = first > 0 && blank(children.get(first - 1));
                let after = blank(children.get(end));
                match ws {
                    "before" if before => first -= 1,
                    "after" if after => end += 1,
                    "both" if before && after => {
                        first -= 1;
                        end += 1;
                    }
                    "before" | "after" | "both" => {
                        return Err(format!("there's no whitespace {ws} it to remove"));
                    }
                    other => return Err(format!("`ws=\"{other}\"` isn't before, after or both")),
                }
            }
            children.drain(first..end);
            merge_text(children);
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn patch(ops: &str) -> String {
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<p:patch xmlns:p="urn:ietf:rfc:7351" xmlns:y="urn:y" target="00ABCDEF01234567">{ops}</p:patch>"#
        )
    }

    const DOC: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<doc xmlns:z="urn:y">
  <note>This is a sample document</note>
  <elem a="foo">
    <child/>
  </elem>
  <elem a="bar">
    <z:child/>
  </elem>
</doc>"#;

    #[test]
    fn the_target_is_read_from_the_root() {
        assert_eq!(target(&patch("")).unwrap(), "00ABCDEF01234567");
        assert!(target("<patch/>").is_err());
    }

    /// The docs' example, which is RFC 5261's.
    #[test]
    fn the_docs_example_applies() {
        let out = apply(
            DOC,
            &patch(
                r#"
    <p:replace sel="doc/note/text()">Patched doc</p:replace>
    <p:remove sel="*/elem[@a='bar']/y:child" ws="both"/>
    <p:add sel="*/elem[@a='bar']" type="@b">new attr</p:add>"#,
            ),
        )
        .unwrap();
        assert_eq!(
            out,
            r#"<?xml version="1.0" encoding="UTF-8"?>
<doc xmlns:z="urn:y">
  <note>Patched doc</note>
  <elem a="foo">
    <child/>
  </elem>
  <elem a="bar" b="new attr"/>
</doc>"#
        );
    }

    #[test]
    fn elements_are_added_where_pos_says() {
        let ops = r#"
    <p:add sel="doc/elem[1]" pos="before"><new n="1"/></p:add>
    <p:add sel="doc/elem[last()]" pos="after"><new n="2"/></p:add>
    <p:add sel="doc" pos="prepend"><!-- first --></p:add>
    <p:add sel="//elem[@a='foo']"><y:added/></p:add>"#;
        let out = apply(DOC, &patch(ops)).unwrap();
        assert!(out.contains("<!-- first -->\n  <note>"), "{out}");
        assert!(out.contains(r#"<new n="1"/><elem a="foo">"#), "{out}");
        // `y` is the document's `z`.
        assert!(out.contains("<child/>\n  <z:added/></elem>"), "{out}");
        assert!(out.contains(r#"</elem><new n="2"/>"#), "{out}");
    }

    #[test]
    fn namespaces_the_document_lacks_are_declared() {
        let out = apply(
            "<doc/>",
            &patch(r#"<p:add sel="doc"><y:a y:b="c"/><plain/></p:add>"#),
        )
        .unwrap();
        assert_eq!(out, r#"<doc><y:a xmlns:y="urn:y" y:b="c"/><plain/></doc>"#);
    }

    #[test]
    fn replace_and_remove_take_what_they_select() {
        let ops = r#"
    <p:replace sel="doc/elem[@a='foo']/@a">baz</p:replace>
    <p:replace sel="doc/note"><note>new <b>bold</b></note></p:replace>
    <p:remove sel="doc/elem[2]"/>
    <p:replace sel="doc/namespace::z">urn:other</p:replace>"#;
        let out = apply(DOC, &patch(ops)).unwrap();
        assert!(out.contains(r#"<elem a="baz">"#), "{out}");
        assert!(out.contains("<note>new <b>bold</b></note>"), "{out}");
        assert!(!out.contains(r#"a="bar""#), "{out}");
        assert!(out.contains(r#"xmlns:z="urn:other""#), "{out}");
    }

    #[test]
    fn selectors_have_to_pick_one_node() {
        let e = apply(DOC, &patch(r#"<p:remove sel="doc/elem"/>"#)).unwrap_err();
        assert!(e.contains("matches 2 nodes"), "{e}");
        let e = apply(DOC, &patch(r#"<p:remove sel="doc/nothing"/>"#)).unwrap_err();
        assert!(e.contains("matches nothing"), "{e}");
        let e = apply(
            DOC,
            &patch(r#"<p:remove sel="doc/elem[contains(@a, 'f')]"/>"#),
        )
        .unwrap_err();
        assert!(e.contains("isn't a selector patchwork can follow"), "{e}");
        let e = apply(DOC, &patch(r#"<p:remove sel="doc"/>"#)).unwrap_err();
        assert!(e.contains("root element"), "{e}");
    }

    #[test]
    fn values_and_text_can_be_matched() {
        let out = apply(
            r#"<r><i><k>one</k></i><i><k>two</k></i><t>x</t><t>y</t></r>"#,
            &patch(
                r#"<p:replace sel="r/i[k='two']/k/text()">2</p:replace><p:remove sel="r/t[.='x']"/>"#,
            ),
        )
        .unwrap();
        assert_eq!(out, "<r><i><k>one</k></i><i><k>2</k></i><t>y</t></r>");
    }

    #[test]
    fn unprefixed_names_are_in_the_patch_default_namespace() {
        let doc = r#"<r xmlns="urn:d"><a/></r>"#;
        let patch = r#"<patch xmlns="urn:d" target="x"><remove sel="r/a"/></patch>"#;
        assert_eq!(apply(doc, patch).unwrap(), r#"<r xmlns="urn:d"/>"#);
    }
}
