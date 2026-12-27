//! Translate KEY_EVENT_RECORDs to the same editing operations as a Unix tty.
//! Windows delivers UTF-16 code units, sometimes in separate reads.
use std::collections::VecDeque;

#[derive(Default)]
pub(super) struct Keys {
    high: Option<u16>,
}

impl Keys {
    pub fn push(&mut self, key: u16, unit: u16, pending: &mut VecDeque<u8>) {
        if unit == 0 {
            // Win32 VK codes. Modifier and other non-text events are ignored.
            let bytes: &[u8] = match key {
                0x23 => b"\x1b[F",  // End
                0x24 => b"\x1b[H",  // Home
                0x25 => b"\x1b[D",  // Left
                0x26 => b"\x1b[A",  // Up
                0x27 => b"\x1b[C",  // Right
                0x28 => b"\x1b[B",  // Down
                0x2e => b"\x1b[3~", // Delete
                _ => return,
            };
            self.high = None;
            pending.extend(bytes);
            return;
        }
        if (0xd800..=0xdbff).contains(&unit) {
            self.high = Some(unit);
            return;
        }
        let scalar = match (self.high.take(), unit) {
            (Some(high), 0xdc00..=0xdfff) => 0x10000 + ((u32::from(high) - 0xd800) << 10) + (u32::from(unit) - 0xdc00),
            _ => u32::from(unit),
        };
        if let Some(c) = char::from_u32(scalar) {
            pending.extend(c.encode_utf8(&mut [0; 4]).as_bytes());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn windows_utf16_keys_and_editor_controls() {
        let mut keys = Keys::default();
        let mut queue = VecDeque::new();
        for unit in "海😀".encode_utf16() {
            keys.push(0, unit, &mut queue);
        }
        for vk in [0x23, 0x24, 0x25, 0x26, 0x27, 0x28, 0x2e, 0x10] {
            keys.push(vk, 0, &mut queue);
        }
        keys.push(0x43, 3, &mut queue);
        assert_eq!(
            queue.make_contiguous(),
            "海😀\x1b[F\x1b[H\x1b[D\x1b[A\x1b[C\x1b[B\x1b[3~\x03".as_bytes()
        );
    }

    #[test]
    fn windows_invalid_surrogate_does_not_consume_next_key() {
        let mut keys = Keys::default();
        let mut queue = VecDeque::new();
        keys.push(0, 0xd800, &mut queue);
        keys.push(0, 13, &mut queue);
        keys.push(0, 0xdc00, &mut queue);
        assert_eq!(queue.make_contiguous(), b"\r");
    }
}
