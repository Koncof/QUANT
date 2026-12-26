//! XPath 1.0 over a whole document, with the place of every match.
use super::tr;
use std::collections::HashMap;
use sxd_xpath::{Context, Factory, Value, nodeset::Node};

/// Prefixes in the document and `d` for the elements without one.
fn prefixes(xml: &str) -> HashMap<String, String> {
    static DECLARED: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r#"xmlns(?::([\w.-]+))?\s*=\s*(?:"([^"]*)"|'([^']*)')"#).unwrap());
    let mut out = HashMap::new();
    for c in DECLARED.captures_iter(xml) {
        let uri = c.get(2).or(c.get(3)).map_or("", |m| m.as_str());
        if !uri.is_empty() {
            out.entry(c.get(1).map_or("d", |m| m.as_str()).to_owned()).or_insert_with(|| uri.to_owned());
        }
    }
    out
}
fn name(node: &Node) -> String {
    let q = |n: sxd_document::QName, prefix: Option<&str>| prefix.map_or(n.local_part().to_owned(), |p| format!("{p}:{}", n.local_part()));
    match node {
        Node::Element(e) => q(e.name(), e.preferred_prefix()),
        Node::Attribute(a) => format!("@{}", q(a.name(), a.preferred_prefix())),
        Node::Text(_) => "text()".into(),
        Node::Comment(_) => "comment()".into(),
        Node::ProcessingInstruction(p) => format!("processing-instruction('{}')", p.target()),
        Node::Namespace(n) => format!("namespace::{}", n.prefix()),
        Node::Root(_) => String::new(),
    }
}
/// `/list/item[2]/@id`
fn place(node: Node) -> String {
    let mut parts = Vec::new();
    let mut now = Some(node);
    while let Some(node) = now {
        if matches!(node, Node::Root(_)) {
            break;
        }
        let own = name(&node);
        let parent = node.parent();
        let same: Vec<Node> = parent.map(|p| p.children()).unwrap_or_default().into_iter().filter(|c| name(c) == own).collect();
        let at = same.iter().position(|c| *c == node);
        parts.push(match at { Some(i) if same.len() > 1 => format!("{own}[{}]", i + 1), _ => own });
        now = parent;
    }
    parts.reverse();
    format!("/{}", parts.join("/"))
}

pub fn find(path: &str, xml: &str, en: bool) -> Option<String> {
    // The library knows no DOCTYPE. Without entities it means nothing here.
    static DOCTYPE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"(?s)<!DOCTYPE[^\[>]*(?:\[.*?\]\s*)?>").unwrap());
    let xml = xml.trim().trim_start_matches('\u{feff}');
    let xml = DOCTYPE.replace(xml, "");
    // Deep nesting would run out of the stack.
    let deep = xml.matches('<').count() > 400_000;
    if path.is_empty() || path.len() > 4000 || deep || depth(&xml) > 400 || path.matches(['(', '[']).count() > 60 {
        return None;
    }
    let package = match sxd_document::parser::parse(&xml) {
        Ok(p) => p,
        Err(e) => return Some(format!("{} {}", tr(en, "XML není v pořádku, chyba je na znaku", "The XML is not valid, the error is at character"), e.location())),
    };
    let expression = match Factory::new().build(path) {
        Ok(Some(e)) => e,
        Ok(None) => return None,
        Err(e) => return Some(format!("{} {e}", tr(en, "Cesta není v pořádku:", "The path is not valid:"))),
    };
    let mut context = Context::new();
    for (prefix, uri) in prefixes(&xml) {
        context.set_namespace(&prefix, &uri);
    }
    let doc = package.as_document();
    Some(match expression.evaluate(&context, doc.root()) {
        Err(e) => format!("{} {e}", tr(en, "Cestu nejde vyhodnotit:", "The path can't be evaluated:")),
        Ok(Value::Boolean(b)) => format!("{}  {b}", tr(en, "Pravda nebo nepravda", "True or false")),
        Ok(Value::Number(n)) => format!("{}  {n}", tr(en, "Číslo", "Number")),
        Ok(Value::String(s)) => format!("{}  {s}", tr(en, "Text", "Text")),
        Ok(Value::Nodeset(set)) => {
            let all = set.document_order();
            let mut out = vec![format!("{} {}", tr(en, "Nalezeno:", "Found:"), all.len())];
            for node in all.iter().take(500) {
                let text = node.string_value();
                let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
                let short: String = text.chars().take(300).collect();
                out.push(format!("{}\n    {short}{}", place(*node), if short.len() < text.len() { "…" } else { "" }));
            }
            out.join("\n")
        }
    })
}
/// How deep the elements are nested, roughly.
fn depth(xml: &str) -> usize {
    let (mut now, mut most) = (0_usize, 0);
    for part in xml.split('<').skip(1) {
        if part.starts_with('/') {
            now = now.saturating_sub(1);
        } else if !part.starts_with(['!', '?']) && !part.split('>').next().unwrap_or("").ends_with('/') {
            now += 1;
            most = most.max(now);
        }
    }
    most
}

#[test]
fn whole_xpath() {
    let xml = "<?xml version=\"1.0\"?><!DOCTYPE shop><shop xmlns:c='urn:c'><item id='1' price='10'>Kůň</item><item id='2' price='25'><c:note>dobrý</c:note></item><!-- x --></shop>";
    let go = |p: &str| find(p, xml, true).unwrap();
    assert_eq!(go("/shop/item[@price > 20]/@id"), "Found: 1\n/shop/item[2]/@id\n    2");
    assert_eq!(go("//item[last()]/c:note"), "Found: 1\n/shop/item[2]/c:note\n    dobrý");
    assert_eq!(go("sum(//@price)"), "Number  35");
    assert_eq!(go("count(//item[contains(., 'Kůň')]) = 1"), "True or false  true");
    assert_eq!(go("string(//item[1])"), "Text  Kůň");
    assert_eq!(go("//comment()"), "Found: 1\n/shop/comment()\n    x");
    assert_eq!(go("//item[1]/following-sibling::*"), "Found: 1\n/shop/item[2]\n    dobrý");
    assert_eq!(find("//d:a", "<a xmlns='urn:x'>1</a>", true).unwrap(), "Found: 1\n/a\n    1");
    assert!(go("//item[").starts_with("The path is not valid") && find("//a", "<a><b></a>", true).unwrap().starts_with("The XML"));
    assert!(find("//a", &format!("{}{}", "<a>".repeat(5000), "</a>".repeat(5000)), true).is_none());
}
