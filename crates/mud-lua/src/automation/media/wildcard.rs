//! Resolve a server's MSP pattern to one local audio filename. The normal
//! loader still validates the selected path, file content and cache limits.
use std::{
    hash::{BuildHasher, RandomState},
    path::Path,
};

pub(super) fn resolve(home: &Path, name: &str) -> Option<String> {
    if name.contains([':', '\\']) || name.split('/').any(|part| matches!(part, "" | "." | "..")) {
        return None;
    }
    if !name.contains(['*', '?']) {
        return Some(name.to_owned());
    }
    let (parent, pattern) = name.rsplit_once('/').unwrap_or(("", name));
    if parent.contains(['*', '?']) || pattern.len() > 255 {
        return None;
    }
    let media = home.canonicalize().ok()?.join("media");
    let directory = media.join(parent).canonicalize().ok()?;
    if !directory.starts_with(&media) {
        return None;
    }

    // A fresh hash seed gives each matching file an equal chance without
    // sorting, allocating a playlist or reading unselected audio.
    let lottery = RandomState::new();
    let mut best = None;
    let mut budget = 1_000_000;
    let pattern: Vec<_> = pattern.chars().collect();
    for (i, entry) in directory.read_dir().ok()?.enumerate() {
        if i >= 1024 {
            return None;
        }
        let entry = entry.ok()?;
        let Ok(file) = entry.file_name().into_string() else {
            continue;
        };
        if file.starts_with('.') || file.contains([':', '\\', '*', '?']) || file.len() > 255 {
            continue;
        }
        let Some((_, extension)) = file.rsplit_once('.') else {
            continue;
        };
        if !matches!(extension.to_ascii_lowercase().as_str(), "wav" | "mp3" | "ogg" | "flac")
            || !matches_pattern(&pattern, &file, &mut budget)?
            || !entry.file_type().ok()?.is_file()
        {
            continue;
        }
        let score = lottery.hash_one(&file);
        if best.as_ref().is_none_or(|(previous, _)| score > *previous) {
            best = Some((score, file));
        }
    }
    let (_, file) = best?;
    Some(if parent.is_empty() {
        file
    } else {
        format!("{parent}/{file}")
    })
}

// Only the latest star needs to absorb more characters. Limit retries
// across the entire directory so long near-matches cannot stall playback.
fn matches_pattern(pattern: &[char], file: &str, budget: &mut usize) -> Option<bool> {
    let text: Vec<_> = file.chars().collect();
    let (mut p, mut t) = (0, 0);
    let mut retry = None;
    while t < text.len() {
        *budget = budget.checked_sub(1)?;
        match pattern.get(p) {
            Some('*') => {
                p += 1;
                retry = Some((p, t));
            }
            Some(c) if *c == '?' || *c == text[t] => {
                p += 1;
                t += 1;
            }
            _ => {
                let Some((after, consumed)) = retry else {
                    return Some(false);
                };
                p = after;
                t = consumed + 1;
                retry = Some((p, t));
            }
        }
    }
    Some(pattern[p..].iter().all(|c| *c == '*'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anchored_unicode_and_bounded_retries() {
        let check = |pattern: &str, file| matches_pattern(&pattern.chars().collect::<Vec<_>>(), file, &mut 1000);
        assert_eq!(check("a**?b*x*", "a雷bzzx"), Some(true));
        assert_eq!(check("a*b*c", "abbbbc"), Some(true));
        assert_eq!(check("a*b", "ab"), Some(true));
        assert_eq!(check("a?b", "ab"), Some(false));
        assert_eq!(check("a*b", "abz"), Some(false));
        assert_eq!(check("a*b", "zab"), Some(false));
        assert_eq!(matches_pattern(&['*', 'b'], "aaaa", &mut 2), None);
    }
}
