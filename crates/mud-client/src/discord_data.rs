//! What a game sends for Discord: the GMCP messages External.Discord.Info and External.Discord.Status.
//! Each message changes only the fields it names.
use serde_json::{Map, Value};

pub type Fields = Map<String, Value>;

const INFO: &[&str] = &["inviteurl", "applicationid"];
const STATUS: &[&str] = &[
    "game",
    "details",
    "state",
    "largeimage",
    "largeimagetext",
    "smallimage",
    "smallimagetext",
    "starttime",
    "endtime",
    "partysize",
    "partymax",
];
/// Discord takes far less. The host checks each field.
const MAX_BYTES: usize = 8192;

pub(crate) fn observe(fields: &mut Fields, data: &[u8]) {
    let Some((module, body)) = std::str::from_utf8(data)
        .ok()
        .filter(|text| text.len() <= MAX_BYTES)
        .and_then(|text| text.split_once(char::is_whitespace))
    else {
        return;
    };
    let known = if module.eq_ignore_ascii_case("External.Discord.Info") {
        INFO
    } else if module.eq_ignore_ascii_case("External.Discord.Status") {
        STATUS
    } else {
        return;
    };
    let Ok(Value::Object(new)) = serde_json::from_str(body) else {
        return;
    };
    // The times replace each other, so an older one must not wait beside a newer one.
    if new.contains_key("starttime") || new.contains_key("endtime") {
        fields.remove("starttime");
        fields.remove("endtime");
    }
    fields.extend(new.into_iter().filter(|(key, _)| known.contains(&key.as_str())));
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn messages_add_up_and_only_their_own_fields_are_kept() {
        let mut fields = Fields::new();
        for message in [
            r#"External.Discord.Info {"applicationid":"12","game":"no"}"#,
            r#"external.discord.status {"game":"Quay","starttime":5,"state":"Pier","applicationid":"13"}"#,
            r#"External.Discord.Status {"state":"Mole","endtime":"9","other":1}"#,
            r#"External.Discord.Status ["game"]"#,
            r#"External.Discord.Hello {"state":"no"}"#,
            "External.Discord.Status",
        ] {
            observe(&mut fields, message.as_bytes());
        }
        let long = format!(r#"External.Discord.Status {{"state":"{}"}}"#, "x".repeat(MAX_BYTES));
        observe(&mut fields, long.as_bytes());
        assert_eq!(
            Value::Object(fields),
            json!({"applicationid":"12","game":"Quay","state":"Mole","endtime":"9"})
        );
    }
}
