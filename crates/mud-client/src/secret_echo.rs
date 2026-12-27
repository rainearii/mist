//! Removes a submitted password from game text while the server has input hidden.
//! Only the password itself goes: many games send their next menu, or "wrong password",
//! before they turn echo back on.
use zeroize::Zeroizing;

/// A shorter secret is only recognised at the start of a line, where an echo
/// begins. Anywhere else it would eat ordinary text.
const DISTINCT: usize = 4;
const KEPT: usize = 8;

#[derive(Default)]
pub(crate) struct SecretEcho {
    secrets: Vec<Zeroizing<Vec<u8>>>,
    /// The end of the last text, while it may still grow into a secret.
    held: Zeroizing<Vec<u8>>,
    held_at_start: bool,
    midline: bool,
    /// The line after the answer has text.
    texted: bool,
}

impl SecretEcho {
    pub fn submitted(&mut self, secret: &[u8]) {
        if secret.is_empty() {
            return;
        }
        if self.secrets.len() == KEPT {
            self.secrets.remove(0);
        }
        self.secrets.push(Zeroizing::new(secret.to_vec()));
        // The echo starts here, straight after the prompt.
        self.midline = false;
        self.texted = false;
    }

    /// Where the first line with text after the answer ends, and so any echo.
    pub fn line_end(&mut self, data: &[u8]) -> Option<usize> {
        let end = data.iter().position(|b| {
            self.texted |= !b.is_ascii_whitespace();
            self.texted && *b == b'\n'
        });
        end.map(|at| at + 1)
    }

    /// The text that may be shown now.
    pub fn filter(&mut self, data: Vec<u8>) -> Vec<u8> {
        if self.secrets.is_empty() {
            return data;
        }
        let held = std::mem::take(&mut self.held);
        if !held.is_empty() {
            self.midline = !self.held_at_start;
        }
        let mut bytes = Zeroizing::new(Vec::with_capacity(held.len() + data.len()));
        bytes.extend_from_slice(&held);
        bytes.extend_from_slice(&data);
        let mut shown = Vec::with_capacity(bytes.len());
        let mut at = 0;
        while at < bytes.len() {
            let rest = &bytes[at..];
            let candidates = || self.secrets.iter().filter(|s| !self.midline || s.len() >= DISTINCT);
            // A longer secret may still be arriving after a shorter one.
            if candidates().any(|s| s.len() > rest.len() && s.starts_with(rest)) {
                self.held = Zeroizing::new(rest.to_vec());
                self.held_at_start = !self.midline;
                break;
            }
            if let Some(length) = candidates().filter(|s| rest.starts_with(s)).map(|s| s.len()).max() {
                at += length;
                continue;
            }
            self.midline = rest[0] != b'\n';
            shown.push(rest[0]);
            at += 1;
        }
        shown
    }

    /// A prompt or the end of hidden input settles the held text. At the start of
    /// a line it is an unfinished echo; after other text it is ordinary text.
    pub fn settle(&mut self) -> Vec<u8> {
        let held = std::mem::take(&mut self.held);
        if held.is_empty() || self.held_at_start {
            return Vec::new();
        }
        self.midline = true;
        held.to_vec()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(secrets: &[&str], text: &str, chunk: usize) -> String {
        let mut echo = SecretEcho::default();
        secrets.iter().for_each(|s| echo.submitted(s.as_bytes()));
        let mut shown = Vec::new();
        for part in text.as_bytes().chunks(chunk) {
            shown.extend(echo.filter(part.to_vec()));
        }
        shown.extend(echo.settle());
        String::from_utf8(shown).unwrap()
    }

    #[test]
    fn only_the_secret_is_removed_however_the_text_is_split() {
        for chunk in 1..12 {
            for (secrets, text, shown) in [
                (
                    &["canary"][..],
                    "\n (1) Pilot can carry\n--> ",
                    "\n (1) Pilot can carry\n--> ",
                ),
                (&["canary"], "canary\nWrong: canary!\n", "\nWrong: !\n"),
                (&["canary"], "a cancanary b", "a can b"),
                (&["canary"], "can", ""),
                (&["canary"], "you can", "you can"),
                (&["ab"], "ab\nab cab\n", "\n cab\n"),
                (&["1"], "1\n (1) Pilot\n", "\n (1) Pilot\n"),
                (&["pass", "password2"], "password2\npass\nok", "\n\nok"),
                (&[""], "menu", "menu"),
            ] {
                assert_eq!(run(secrets, text, chunk), shown, "{text:?} in {chunk}");
            }
        }
    }
}
