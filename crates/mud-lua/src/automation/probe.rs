//! Records what triggers match, in place of running them. The host uses it to
//! try a draft trigger on a recording, in a session of its own.
use mud_core::automation::{LineInput, Match};

/// Characters shown of one line, and of one capture.
const LINE: usize = 500;
const CAPTURE: usize = 200;
/// Captures shown of one match.
const CAPTURES: usize = 40;

pub struct Probe {
    /// Matches to keep. Later ones are only counted.
    limit: usize,
    cancelled: Box<dyn Fn() -> bool>,
    pub count: usize,
    pub found: Vec<Found>,
}

pub struct Found {
    /// The line that completed the match.
    pub line: String,
    /// One row of captures for each pattern that took part.
    pub rows: Vec<Vec<Group>>,
    /// Some captures were left out.
    pub more: bool,
}

pub struct Group {
    pub name: Option<String>,
    /// None for a group that took no part.
    pub text: Option<String>,
}

fn short(text: &str, limit: usize) -> String {
    match text.char_indices().nth(limit) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}

impl Probe {
    /// `cancelled` is asked before every trigger, also in the middle of a packet.
    pub fn new(limit: usize, cancelled: impl Fn() -> bool + 'static) -> Self {
        Self {
            limit,
            cancelled: Box::new(cancelled),
            count: 0,
            found: vec![],
        }
    }

    pub fn cancelled(&self) -> bool {
        (self.cancelled)()
    }

    pub(super) fn record<'a>(&mut self, line: LineInput, rows: impl Iterator<Item = &'a Match>) {
        self.count += 1;
        if self.found.len() >= self.limit {
            return;
        }
        let mut room = CAPTURES;
        let mut more = false;
        let rows = rows
            .map(|row| {
                let shown = row.captures.len().min(room);
                room -= shown;
                more |= shown < row.captures.len();
                let name = |at| row.named_indices.iter().find(|(_, i)| *i == at);
                row.captures[..shown]
                    .iter()
                    .enumerate()
                    .map(|(i, capture)| Group {
                        name: name(i).map(|(name, _)| name.clone()),
                        text: (capture.position >= 0).then(|| short(&capture.text, CAPTURE)),
                    })
                    .collect()
            })
            .collect();
        self.found.push(Found {
            line: short(line.text.trim_end_matches('\n'), LINE),
            rows,
            more,
        });
    }
}
