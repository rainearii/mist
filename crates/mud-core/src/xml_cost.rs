//! Guards the XML parser against small documents that take it minutes.
//!
//! roxmltree compares every attribute of an element with the others, copies
//! the namespaces in scope for each element that declares one, and searches
//! them for each name. A file a game sends can make all of that quadratic.

/// Comparisons allowed for one document, well under a second of work.
const LIMIT: u64 = 200_000_000;

/// Whether parsing `xml` costs an ordinary amount for its size. Anything
/// malformed is left for the parser to refuse.
pub fn affordable(xml: &str) -> bool {
    let bytes = xml.as_bytes();
    let mut work = 0u64;
    let mut scope = 1u64;
    let mut outer = Vec::new();
    let mut at = 0;
    while let Some(found) = xml[at..].find('<') {
        at += found;
        let rest = &xml[at..];
        let skipped = [("<!--", "-->"), ("<![CDATA[", "]]>"), ("<?", "?>")]
            .into_iter()
            .find(|(open, _)| rest.starts_with(open));
        if let Some((open, close)) = skipped {
            let Some(end) = rest[open.len()..].find(close) else {
                return true;
            };
            at += open.len() + end + close.len();
            continue;
        }
        if rest.starts_with("</") {
            scope = outer.pop().unwrap_or(1);
            at += 2;
            continue;
        }
        at += 1;
        let (mut attributes, mut declared) = (0u64, 0u64);
        let mut boundary = false;
        loop {
            let Some(&byte) = bytes.get(at) else {
                return true;
            };
            match byte {
                b'>' => break,
                b'"' | b'\'' => {
                    let Some(end) = bytes[at + 1..].iter().position(|b| *b == byte) else {
                        return true;
                    };
                    at += end + 1;
                }
                b'=' => attributes += 1,
                b'x' if boundary && bytes[at..].starts_with(b"xmlns") => declared += 1,
                _ => {}
            }
            boundary = byte.is_ascii_whitespace() || matches!(byte, b'"' | b'\'');
            at += 1;
        }
        let inner = scope + declared;
        work = work
            .saturating_add(attributes * attributes / 2)
            .saturating_add(inner * (1 + attributes + declared));
        if work > LIMIT {
            return false;
        }
        if bytes[at - 1] != b'/' {
            outer.push(scope);
            scope = inner;
        }
        at += 1;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::affordable;

    fn attributes(count: usize, name: &str) -> String {
        (0..count).map(|i| format!(" {name}{i}='u'")).collect()
    }

    #[test]
    fn ordinary_documents_pass_and_quadratic_ones_do_not() {
        let rooms = "<room id='1' area=\"2\" x='0' y='0' z='0'><exit to='>'/></room>".repeat(100_000);
        for xml in [
            String::new(),
            format!("<map xmlns='u' xmlns:x='v'>{rooms}</map>"),
            format!("<Host{}/>", attributes(500, "m")),
            // Each declaration ends with its element.
            format!("<svg>{}</svg>", "<use xmlns:l='u'></use>".repeat(100_000)),
            format!("<!-- <a{0}> --><a><![CDATA[<a{0}>]]></a>", attributes(64_000, "a")),
            format!("<a b=\"{}\"/>", " c='d' xmlns:e='f'".repeat(64_000)),
            "<a b='".into(),
            "<a".into(),
            "</a></a><!--".into(),
        ] {
            assert!(affordable(&xml), "{}", &xml[..xml.len().min(80)]);
        }
        for xml in [
            format!("<a{}/>", attributes(64_000, "a")),
            format!("<a{}>{}</a>", attributes(10_000, "xmlns:a"), "<b/>".repeat(20_000)),
            format!(
                "<a{}>{}</a>",
                attributes(5_000, "xmlns:a"),
                "<b xmlns='u'/>".repeat(20_000)
            ),
            "<a xmlns='u'>".repeat(20_000),
        ] {
            assert!(!affordable(&xml), "{}", &xml[..80]);
        }
    }
}
