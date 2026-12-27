//! Synchronous recursive directory notifications for the diagnostic helper.
//! Paths are display-only. The watcher never opens a file named in an event.

use std::io;

const OVERFLOW: &str = "overflow directory changes lost, rescan the portable folder";

/// Blocks and reports each change below `root` until reading the notifications fails.
#[cfg(windows)]
pub fn watch(root: &std::path::Path, report: impl Fn(&str)) -> io::Result<()> {
    use std::fs::OpenOptions;
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    use std::ptr::null_mut;
    use windows_sys::Win32::{
        Foundation::ERROR_NOTIFY_ENUM_DIR,
        Storage::FileSystem::{
            ReadDirectoryChangesW, FILE_FLAG_BACKUP_SEMANTICS, FILE_LIST_DIRECTORY, FILE_NOTIFY_CHANGE_ATTRIBUTES,
            FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE,
            FILE_NOTIFY_CHANGE_SIZE, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
        },
    };

    let directory = OpenOptions::new()
        .access_mode(FILE_LIST_DIRECTORY)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(root)?;
    // Windows requires DWORD alignment. Network shares limit the buffer to 64 KiB.
    #[repr(align(4))]
    struct Buffer([u8; 64 * 1024]);
    let mut buffer = Buffer([0; 64 * 1024]);
    let filters = FILE_NOTIFY_CHANGE_FILE_NAME
        | FILE_NOTIFY_CHANGE_DIR_NAME
        | FILE_NOTIFY_CHANGE_SIZE
        | FILE_NOTIFY_CHANGE_LAST_WRITE
        | FILE_NOTIFY_CHANGE_ATTRIBUTES;
    loop {
        let mut used = 0;
        // SAFETY: The file handle and writable, aligned storage stay alive
        // throughout this synchronous call. There is no outstanding callback.
        let ok = unsafe {
            ReadDirectoryChangesW(
                directory.as_raw_handle(),
                buffer.0.as_mut_ptr().cast(),
                buffer.0.len() as u32,
                1,
                filters,
                &mut used,
                null_mut(),
                None,
            )
        };
        if ok == 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() == Some(ERROR_NOTIFY_ENUM_DIR as i32) {
                report(OVERFLOW);
                continue;
            }
            return Err(error);
        }
        let bytes = buffer.0.get(..used as usize).ok_or_else(invalid)?;
        parse(bytes, &report)?;
    }
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid Windows directory notification")
}

// FILE_NOTIFY_INFORMATION has a 12-byte header and a variable-length,
// unterminated UTF-16 name. NextEntryOffset includes any alignment padding.
fn parse(mut bytes: &[u8], report: &impl Fn(&str)) -> io::Result<()> {
    if bytes.is_empty() {
        report(OVERFLOW);
        return Ok(());
    }
    loop {
        let header = bytes.first_chunk::<12>().ok_or_else(invalid)?;
        let word = |i: usize| u32::from_le_bytes([header[i], header[i + 1], header[i + 2], header[i + 3]]);
        let next = word(0) as usize;
        let action = match word(4) {
            1 => "added",
            2 => "removed",
            3 => "modified",
            4 => "renamed-from",
            5 => "renamed-to",
            _ => return Err(invalid()),
        };
        let length = word(8) as usize;
        if length == 0 || !length.is_multiple_of(2) {
            return Err(invalid());
        }
        let record = if next == 0 {
            bytes
        } else {
            // Wine can pack records without the usual DWORD padding. We
            // decode byte slices so both layouts are safe to consume.
            let packed = next.checked_sub(12) == Some(length);
            if (!packed && !next.is_multiple_of(4)) || next >= bytes.len() {
                return Err(invalid());
            }
            &bytes[..next]
        };
        let name = record
            .get(12..)
            .and_then(|tail| tail.get(..length))
            .ok_or_else(invalid)?;
        let units = name.as_chunks::<2>().0.iter().copied().map(u16::from_le_bytes);
        let mut line = format!("{action} ");
        for item in char::decode_utf16(units) {
            match item {
                Ok(ch) if ch.is_control() || matches!(ch, '\u{2028}' | '\u{2029}') => line.extend(ch.escape_default()),
                Ok(ch) => line.push(ch),
                Err(err) => line.push_str(&format!("\\u{{{:x}}}", err.unpaired_surrogate())),
            }
        }
        report(&line);
        if next == 0 {
            return Ok(());
        }
        bytes = &bytes[next..];
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn event(action: u32, name: &str, last: bool) -> Vec<u8> {
        let utf16: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let size = (12 + utf16.len()).next_multiple_of(4);
        let mut bytes = vec![0; size];
        if !last {
            bytes[..4].copy_from_slice(&(size as u32).to_le_bytes());
        }
        bytes[4..8].copy_from_slice(&action.to_le_bytes());
        bytes[8..12].copy_from_slice(&(utf16.len() as u32).to_le_bytes());
        bytes[12..12 + utf16.len()].copy_from_slice(&utf16);
        bytes
    }

    #[test]
    fn bounded_unicode_names_and_rename_pairs() {
        let mut batch = event(4, "data\\海😀", false);
        batch.extend(event(5, "data\\new path", true));
        let lines = RefCell::new(Vec::new());
        parse(&batch, &|s| lines.borrow_mut().push(s.to_owned())).unwrap();
        assert_eq!(
            lines.into_inner(),
            ["renamed-from data\\海😀", "renamed-to data\\new path"]
        );
    }

    #[test]
    fn rename_pair_without_alignment_padding() {
        let mut batch = event(4, "nested\\航海.txt", false);
        batch.truncate(38);
        batch[..4].copy_from_slice(&38u32.to_le_bytes());
        batch.extend(event(5, "nested\\renamed.txt", true));
        let lines = RefCell::new(Vec::new());
        parse(&batch, &|s| lines.borrow_mut().push(s.to_owned())).unwrap();
        assert_eq!(
            lines.into_inner(),
            ["renamed-from nested\\航海.txt", "renamed-to nested\\renamed.txt"]
        );
    }

    #[test]
    fn reports_loss_and_escapes_invalid_units_and_line_breaks() {
        let mut data = event(1, "x\n", true);
        data[12..14].copy_from_slice(&0xd800u16.to_le_bytes());
        let lines = RefCell::new(Vec::new());
        for input in [&[][..], data.as_slice()] {
            parse(input, &|s| lines.borrow_mut().push(s.to_owned())).unwrap();
        }
        assert_eq!(lines.into_inner(), [OVERFLOW, "added \\u{d800}\\n"]);
    }

    #[test]
    fn rejects_truncated_overlapping_and_misaligned_records() {
        let original = event(3, "file", true);
        for truncated in 1..original.len() {
            assert!(parse(&original[..truncated], &|_| panic!()).is_err());
        }
        for (index, value) in [
            (0, 4u32),
            (0, 16),
            (0, 19),
            (0, 20),
            (0, u32::MAX),
            (4, 0),
            (8, 0),
            (8, 7),
            (8, u32::MAX - 1),
        ] {
            let mut bytes = original.clone();
            bytes[index..index + 4].copy_from_slice(&value.to_le_bytes());
            assert!(parse(&bytes, &|_| panic!()).is_err());
        }
    }
}
