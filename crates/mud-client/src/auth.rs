//! Credential names used to exclude private protocol branches from inspection.

/// Accept a protocol name, dotted path or individual object key. Separators
/// within a field vary across servers (e.g. accessToken and ACCESS_TOKEN).
pub fn sensitive_field(key: &str) -> bool {
    key.split(['.', '/', ':']).any(|field| {
        let name = field
            .bytes()
            .filter(u8::is_ascii_alphanumeric)
            .map(|b| b.to_ascii_lowercase() as char)
            .collect::<String>();
        matches!(
            name.as_str(),
            "pass"
                | "pwd"
                | "passwd"
                | "pin"
                | "otp"
                | "totp"
                | "mfa"
                | "2fa"
                | "user"
                | "username"
                | "email"
                | "account"
                | "accountname"
                | "accountid"
                | "private"
                | "bearer"
                | "apikey"
                | "xapikey"
                | "setcookie"
                | "recoverycode"
                | "backupcode"
                | "clientassertion"
                | "accesskey"
                | "privatekey"
                | "sshkey"
                | "challenge"
                | "nonce"
                | "signature"
                | "cookie"
                | "cookies"
                | "jwt"
                | "sso"
                | "oidc"
                | "pkce"
                | "codeverifier"
                | "codechallenge"
                | "devicecode"
                | "passkey"
                | "webauthn"
                | "pair"
                | "pairing"
                | "paircode"
                | "pairingcode"
                | "signin"
                | "connect"
        ) || [
            "auth",
            "login",
            "password",
            "passphrase",
            "credential",
            "token",
            "secret",
            "ticket",
            "session",
        ]
        .iter()
        .any(|word| name.contains(word))
    })
}

/// Check the original JSON before dispatch, including escaped or repeated
/// keys that converting to a map would otherwise collapse.
pub fn public_gmcp(raw: &str) -> bool {
    let (module, mut body) = raw.split_once(char::is_whitespace).unwrap_or((raw, ""));
    if module.is_empty() || sensitive_field(module) {
        return false;
    }
    if body.is_empty() {
        return true;
    }
    if serde_json::from_str::<serde::de::IgnoredAny>(body).is_err() {
        return false;
    }
    while let Some(i) = body.find('"') {
        let mut strings = serde_json::Deserializer::from_str(&body[i..]).into_iter::<String>();
        let Some(Ok(value)) = strings.next() else { return false };
        body = &body[i + strings.byte_offset()..];
        if body.trim_start().starts_with(':') && sensitive_field(&value) {
            return false;
        }
    }
    true
}

/// Common in-band login/change-password commands. Keep in sync with ui/app.ts.
pub fn credential_command(line: &str) -> bool {
    line.split([';', '\r', '\n']).any(|part| {
        let mut args = part.split_whitespace();
        let Some(verb) = args.next() else { return false };
        args.next().is_some()
            && matches!(
                verb.trim_start_matches(['@', '/']).to_ascii_lowercase().as_str(),
                "connect"
                    | "con"
                    | "login"
                    | "auth"
                    | "authenticate"
                    | "password"
                    | "passwd"
                    | "passphrase"
                    | "token"
                    | "pin"
                    | "otp"
                    | "totp"
                    | "newpassword"
                    | "changepassword"
            )
    })
}

pub(crate) fn password_prompt(line: &str) -> bool {
    if line.len() > 160 {
        return false;
    }
    let text = line.trim_end().trim_end_matches([':', '>', '?']).trim_end();
    if text == line.trim_end() {
        return false;
    }
    matches!(
        text.split_whitespace()
            .next_back()
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str(),
        "password" | "passphrase" | "otp" | "totp" | "pin"
    )
}

/// A whole line that asks for a password and says nothing else. Unlike an
/// unfinished line, it can just as well be another player talking about one.
pub(crate) fn password_line(line: &str) -> bool {
    const ASKING: &[&str] = &[
        "a",
        "account",
        "again",
        "and",
        "character",
        "choose",
        "confirm",
        "correct",
        "current",
        "desired",
        "enter",
        "existing",
        "game",
        "give",
        "input",
        "is",
        "login",
        "new",
        "now",
        "old",
        "one-time",
        "or",
        "player",
        "please",
        "provide",
        "re-enter",
        "reenter",
        "repeat",
        "retype",
        "secret",
        "the",
        "then",
        "to",
        "type",
        "user",
        "username",
        "verify",
        "what",
        "what's",
        "your",
        "password",
        "passphrase",
        "otp",
        "totp",
        "pin",
    ];
    password_prompt(line)
        && line
            .split_whitespace()
            .map(|word| word.trim_matches(|c: char| !c.is_alphanumeric()).to_ascii_lowercase())
            .all(|word| word.is_empty() || ASKING.contains(&word.as_str()))
}

// Best effort for protocol diagnostics and credential labels printed by
// packages. Drop the whole line to cover quoted or multi-word values.
pub fn private_line(text: &str) -> bool {
    text.match_indices(['=', ':']).any(|(index, _)| {
        let prefix = text[..index].trim_end_matches([' ', '\t', '"', '\'']);
        let key = prefix
            .split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '_' | '-' | '.'))
            .next_back()
            .unwrap_or("");
        sensitive_field(key)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_private_protocol_fields() {
        for name in [
            "Char.Login.Default",
            "AUTH",
            "OAuth2",
            "Mist.OIDC.Accepted",
            "code_verifier",
            "deviceCode",
            "passkey",
            "WebAuthn",
            "pass",
            "auth_token",
            "API-Key",
            "AuthToken",
            "login",
            "sessionId",
            "ticket",
            "credentials",
            "PairingCode",
            "ClientSecret",
            "confirmPassphrase",
            "recovery_code",
            "backup-code",
            "X-API-Key",
            "Set-Cookie",
            "client_assertion",
        ] {
            assert!(sensitive_field(name), "{name}");
        }
        for name in ["Char.Vitals", "Room.Info", "hp", "key", "Char.Name"] {
            assert!(!sensitive_field(name), "{name}");
        }
    }
}
