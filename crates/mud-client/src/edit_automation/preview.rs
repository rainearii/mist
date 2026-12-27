//! Test one text pattern without access to the session, callbacks or command queue.
use mud_core::automation::{LineInput, Pattern, Regex, Trigger};
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum TextPattern {
    Regex(String),
    Substring(String),
    Begin(String),
    Exact(String),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Preview {
    pattern: TextPattern,
    sample: String,
    all: bool,
    #[serde(default)]
    alias: bool,
}

impl Preview {
    pub(super) fn run(self) -> Result<Value, String> {
        const MATCH_LIMIT: usize = 64;
        const CAPTURE_LIMIT: usize = 256;
        let sample = self.sample.as_str();
        let source = match &self.pattern {
            TextPattern::Regex(s) | TextPattern::Substring(s) | TextPattern::Begin(s) | TextPattern::Exact(s) => s,
        };
        if sample.len() > 4096 || source.len() > 4096 || sample.contains(['\r', '\n']) {
            return Err("Use one sample line and a pattern of at most 4096 bytes each.".into());
        }
        let mut matches = Vec::new();
        let mut truncated = false;
        if let TextPattern::Regex(pattern) = self.pattern {
            let regex = Regex::new(&pattern)?;
            if regex.capture_count() > CAPTURE_LIMIT {
                return Err("Preview supports up to 255 capture groups.".into());
            }
            let mut names = vec![None; regex.capture_count()];
            for (name, i) in regex.names() {
                names[i] = Some(name);
            }
            let mut from = 0;
            let mut remaining = CAPTURE_LIMIT;
            // Use the same non-overlapping search and empty-match advance as
            // Regex::captures. Read spans incrementally to bound the result.
            if !self.alias && (sample.is_empty() || pattern.is_empty()) {
                return Ok(json!({"matches":[], "truncated":false}));
            }
            while let Some(spans) = regex.spans_at(sample, from)? {
                if matches.len() == MATCH_LIMIT || remaining < spans.len() {
                    truncated = true;
                    break;
                }
                let (start, end) = spans[0].ok_or("Missing full match")?;
                remaining -= spans.len();
                let row: Vec<Value> = spans
                    .into_iter()
                    .enumerate()
                    .map(|(i, span)| {
                        let Some((a, b)) = span else { return Value::Null };
                        let mut capture = json!({
                            "text": &sample[a..b],
                            "start": sample[..a].encode_utf16().count(),
                            "end": sample[..b].encode_utf16().count(),
                        });
                        if let Some(name) = names[i] {
                            capture["name"] = json!(name);
                        }
                        capture
                    })
                    .collect();
                matches.push(row);
                if !(self.alias || self.all) {
                    break;
                }
                from = end;
                if start == end {
                    let Some(next) = sample[end..].chars().next() else {
                        break;
                    };
                    from += next.len_utf8();
                }
            }
        } else {
            if self.alias {
                return Err("Aliases require a regular expression.".into());
            }
            let pattern = match self.pattern {
                TextPattern::Substring(s) => Pattern::Substring(s),
                TextPattern::Begin(s) => Pattern::BeginOfLine(s),
                TextPattern::Exact(s) => Pattern::Exact(s),
                TextPattern::Regex(_) => unreachable!(),
            };
            let trigger = Trigger {
                patterns: vec![pattern],
                match_all: self.all,
                ..Default::default()
            };
            if let Some(found) = trigger.matches(LineInput {
                regex_text: None,
                text: sample,
                is_prompt: false,
                style: None,
            }) {
                truncated = found.captures.len() > MATCH_LIMIT;
                for c in found.captures.into_iter().take(MATCH_LIMIT) {
                    matches.push(vec![json!({"text":c.text,"start":c.position,"end":c.position + c.text.encode_utf16().count() as i32})]);
                }
            }
        }
        Ok(json!({"matches":matches,"truncated":truncated}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(pattern: Value, line: &str) -> Preview {
        serde_json::from_value(json!({"sample":line,"pattern":pattern,"all":true})).unwrap()
    }

    #[test]
    fn alias_and_trigger_previews_preserve_ranges_and_unmatched_groups() {
        let mut p = sample(json!({"regex":"(?<word>猫)(a)?"}), "🍵猫猫a");
        p.all = false;
        let first = p.run().unwrap();
        assert_eq!(first["matches"].as_array().unwrap().len(), 1);
        assert_eq!(
            first["matches"][0][1],
            json!({"name":"word","start":2,"end":3,"text":"猫"})
        );
        assert_eq!(first["matches"][0][2], Value::Null);
        let mut alias = sample(json!({"regex":"(?<=猫)(?=猫|a)"}), "🍵猫猫a");
        alias.alias = true;
        alias.all = false;
        let found = alias.run().unwrap();
        assert_eq!(found["matches"][0][0]["start"], 3);
        assert_eq!(found["matches"][1][0]["start"], 4);
        let literal = sample(json!({"substring":"aa"}), "aaa").run().unwrap();
        assert_eq!(literal["matches"][1][0]["start"], 1);
        for kind in ["begin", "exact"] {
            let result = sample(json!({(kind):"aa"}), "baa").run().unwrap();
            assert_eq!(result["matches"], json!([]));
        }
        // An empty pattern never fires, so the test must not show a match.
        for kind in ["substring", "begin", "exact", "regex"] {
            let result = sample(json!({(kind):""}), "baa").run().unwrap();
            assert_eq!(result["matches"], json!([]), "{kind}");
        }
    }

    #[test]
    fn rejects_invalid_and_nontext_patterns_and_limits_results() {
        assert!(serde_json::from_value::<Preview>(
            json!({"sample":"x","pattern":{"lua_condition":"return true"},"all":true})
        )
        .is_err());
        for pattern in ["(".to_owned(), "()".repeat(256), "a".repeat(4097)] {
            assert!(sample(json!({"regex":pattern}), "a").run().is_err());
        }
        let result = sample(json!({"regex":"."}), &"a".repeat(65)).run().unwrap();
        assert_eq!(result["truncated"], true);
        assert_eq!(result["matches"].as_array().unwrap().len(), 64);
        let result = sample(json!({"regex":"(a)()()()"}), &"a".repeat(64)).run().unwrap();
        assert_eq!(result["matches"].as_array().unwrap().len(), 51);
        assert_eq!(result["truncated"], true);
        assert!(sample(json!({"regex":"."}), "one\ntwo").run().is_err());
    }
}
