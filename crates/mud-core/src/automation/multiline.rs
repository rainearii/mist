//! Ordered AND trigger conditions, corresponding to TTrigger::updateMultistates
//! and TMatchState. Each non-empty line can open one new match and advance
//! any number of older ones, including through multiple conditions.
use super::{LineInput, Match, Pattern, Trigger};
use std::collections::HashMap;
use std::mem::size_of;

// Limit both the number of open matches and capture data retained or returned
// on a single turn. A long final capture might otherwise be copied into every
// concurrent match. Oversized matches are discarded, never fired partially.
const CAPTURE_BUDGET: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone)]
struct Pending<S> {
    remaining: u32,
    spacer: u32,
    rows: Vec<(Match, S)>,
    bytes: usize,
}

/// One active window per multiline trigger. Clear it on disconnect or disable.
#[derive(Debug, Clone)]
pub struct Multiline<S = ()> {
    delta: u32,
    pending: Vec<Pending<S>>,
}

impl Multiline {
    pub const MAX_DELTA: u32 = 1024;

    pub fn new(delta: u32) -> Self {
        Self::with_sources(delta)
    }

    /// Return completed capture tables, oldest start first. A delta of n
    /// allows the first line plus n subsequent non-empty lines. Completion
    /// is checked before expiration, as in TTrigger::match.
    pub fn feed(&mut self, trigger: &Trigger, line: LineInput<'_>) -> Vec<Vec<Match>> {
        self.feed_with(trigger, line, |_, _| {})
    }

    /// Report matching rows while the original console line is still available.
    /// An overlapping sequence can consume a row more than once but paints it once.
    pub fn feed_with(
        &mut self,
        trigger: &Trigger,
        line: LineInput<'_>,
        mut on_hit: impl FnMut(&Pattern, &Match),
    ) -> Vec<Vec<Match>> {
        self.feed_tracked(trigger, line, |pattern, row| {
            on_hit(pattern, row);
            ((), 0)
        })
        .into_iter()
        .map(|rows| rows.into_iter().map(|(row, ())| row).collect())
        .collect()
    }
}

impl<S: Clone + Default> Multiline<S> {
    pub fn with_sources(delta: u32) -> Self {
        Self {
            delta: delta.min(Multiline::MAX_DELTA),
            pending: Vec::new(),
        }
    }

    pub fn clear(&mut self) {
        self.pending.clear();
    }

    /// Carry the host's source metadata with each capture. Charge retained
    /// allocations to the same budget as the captures, including overlaps.
    pub fn feed_tracked(
        &mut self,
        trigger: &Trigger,
        line: LineInput<'_>,
        mut on_hit: impl FnMut(&Pattern, &Match) -> (S, usize),
    ) -> Vec<Vec<(Match, S)>> {
        if self.delta == 0 {
            let Some(rows) = trigger.match_all_conditions(line) else {
                return Vec::new();
            };
            return vec![trigger
                .conditions()
                .zip(rows)
                .map(|(pattern, row)| {
                    let (source, _) = on_hit(pattern, &row);
                    (row, source)
                })
                .collect()];
        }
        if line.text.is_empty() || trigger.is_group() {
            return Vec::new();
        }

        let conditions: Vec<_> = trigger.conditions().collect();
        self.pending.push(Pending {
            remaining: self.delta,
            spacer: 0,
            rows: Vec::new(),
            bytes: 0,
        });
        // Evaluate a given pattern only once per line even if many starts
        // have reached that condition. Do not run unreachable patterns.
        let mut cache = HashMap::new();
        let mut cache_bytes = CAPTURE_BUDGET;
        let mut completed = Vec::new();
        let mut budget = CAPTURE_BUDGET;
        self.pending.retain_mut(|state| {
            let Some(mut room) = budget.checked_sub(state.bytes) else {
                return false;
            };
            while let Some(&pattern) = conditions.get(state.rows.len()) {
                // TMatchState::lineSpacerMatch counts per start, not per
                // pattern. An older match may advance while a newer one waits.
                if let Pattern::Spacer(lines) = pattern {
                    if state.rows.is_empty() {
                        return false;
                    }
                    if state.spacer < *lines {
                        state.spacer += 1;
                        break;
                    }
                    state.spacer = 0;
                    let Some(left) = room.checked_sub(size_of::<(Match, S)>()) else {
                        return false;
                    };
                    room = left;
                    state.bytes += size_of::<(Match, S)>();
                    state.rows.push((Match::default(), S::default()));
                    continue;
                }
                let result = cache.entry(state.rows.len()).or_insert_with(|| {
                    let Some(row) = trigger.match_pattern(pattern, line) else {
                        return Ok(None);
                    };
                    let (source, extra) = on_hit(pattern, &row);
                    let bytes = charge(&row).saturating_add(size_of::<S>()).saturating_add(extra);
                    cache_bytes = cache_bytes.checked_sub(bytes).ok_or(())?;
                    Ok(Some((bytes, (row, source))))
                });
                let (bytes, row) = match result.as_ref() {
                    Ok(Some(hit)) => hit,
                    Ok(None) => break,
                    Err(()) => return false,
                };
                let Some(left) = room.checked_sub(*bytes) else {
                    return false;
                };
                room = left;
                state.bytes += bytes;
                state.rows.push(row.clone());
            }
            if state.rows.len() == conditions.len() {
                budget = room;
                completed.push(std::mem::take(&mut state.rows));
                return false;
            }
            if state.rows.is_empty() || state.remaining == 0 {
                return false;
            }
            budget = room;
            state.remaining -= 1;
            true
        });
        completed
    }
}

fn charge(row: &Match) -> usize {
    size_of::<Match>()
        + row
            .captures
            .iter()
            .map(|c| size_of_val(c) + c.text.len())
            .sum::<usize>()
        + row
            .named
            .iter()
            .map(|pair| size_of_val(pair) + pair.0.len() + pair.1.len())
            .sum::<usize>()
        + row
            .named_indices
            .iter()
            .map(|pair| size_of_val(pair) + pair.0.len())
            .sum::<usize>()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::automation::Regex;

    fn line(text: &str) -> LineInput<'_> {
        LineInput {
            regex_text: None,
            text,
            is_prompt: false,
            style: None,
        }
    }

    fn trigger() -> Trigger {
        Trigger {
            patterns: vec![
                Pattern::Regex(Regex::new("^take ([a-z]+)").unwrap()),
                Pattern::Substring("worth".into()),
                Pattern::Regex(Regex::new("([0-9]+) gold$").unwrap()),
            ],
            ..Trigger::default()
        }
    }

    #[test]
    fn overlap_finishes_oldest_first_with_same_line_tail() {
        let trigger = trigger();
        let mut window = Multiline::new(2);
        for text in ["take ruby", "", "take pearl"] {
            assert!(window.feed(&trigger, line(text)).is_empty());
        }
        let rows = window.feed(&trigger, line("worth 15 gold"));
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0][0].captures[1].text, "ruby");
        assert_eq!(rows[1][0].captures[1].text, "pearl");
        for row in rows {
            assert_eq!(row[2].captures[1].text, "15");
        }
        assert!(window.feed(&trigger, line("worth 15 gold")).is_empty());
    }

    #[test]
    fn expiry_counts_from_start_and_clear_forgets_pending_matches() {
        let trigger = trigger();
        let mut window = Multiline::new(1);
        for text in ["take ruby", "worth", "5 gold", "take pearl"] {
            assert!(window.feed(&trigger, line(text)).is_empty());
        }
        window.clear();
        assert!(window.feed(&trigger, line("worth 15 gold")).is_empty());
        let mut single = Multiline::new(0);
        assert!(single.feed(&trigger, line("take shell")).is_empty());
        assert!(single.feed(&trigger, line("worth 1 gold")).is_empty());
        assert_eq!(single.feed(&trigger, line("take gem worth 2 gold")).len(), 1);
    }

    #[test]
    fn spacer_advances_overlapping_starts_independently_and_preserves_row_numbers() {
        let mut trigger = trigger();
        trigger.patterns.insert(1, Pattern::Spacer(2));
        let mut window = Multiline::new(2);
        for text in ["take ruby", "", "take pearl worth 1 gold"] {
            assert!(window.feed(&trigger, line(text)).is_empty());
        }
        for (text, item, gold) in [("worth 2 gold", "ruby", "2"), ("worth 3 gold", "pearl", "3")] {
            let matches = window.feed(&trigger, line(text));
            assert_eq!(matches.len(), 1);
            assert_eq!(matches[0][0].captures[1].text, item);
            assert_eq!(matches[0][1], Match::default());
            assert_eq!(matches[0][3].captures[1].text, gold);
        }
    }

    #[test]
    fn consecutive_and_trailing_spacers_respect_the_original_deadline() {
        let mut trigger = trigger();
        trigger.patterns.truncate(1);
        trigger.patterns.extend([Pattern::Spacer(1), Pattern::Spacer(1)]);
        for delta in [0, 1, 2] {
            let mut window = Multiline::new(delta);
            for text in ["take ruby", "first"] {
                assert!(window.feed(&trigger, line(text)).is_empty());
            }
            let complete = window.feed(&trigger, line("second"));
            assert_eq!(complete.len(), usize::from(delta == 2));
        }
        trigger.patterns[1..].fill(Pattern::Spacer(0));
        for delta in [0, 1] {
            let mut window = Multiline::new(delta);
            let matches = window.feed(&trigger, line("take ruby"));
            assert_eq!(matches[0][1..], [Match::default(), Match::default()]);
        }
    }

    #[test]
    fn large_captures_cannot_accumulate_without_limit() {
        let trigger = Trigger {
            patterns: vec![Pattern::Regex(Regex::new("^x+$").unwrap()), Pattern::Prompt],
            ..Trigger::default()
        };
        let mut window = Multiline::new(u32::MAX);
        assert_eq!(window.delta, Multiline::MAX_DELTA);
        let text = "x".repeat(256 * 1024);
        for _ in 0..20 {
            window.feed(&trigger, line(&text));
        }
        assert!(!window.pending.is_empty());
        assert!(window.pending.len() < 20);
        assert!(window.pending.iter().map(|s| s.bytes).sum::<usize>() <= CAPTURE_BUDGET);
        let finished = window.feed(
            &trigger,
            LineInput {
                regex_text: None,
                style: None,
                text: ">",
                is_prompt: true,
            },
        );
        assert!(!finished.is_empty());
        assert!(window.pending.is_empty());
    }
}
