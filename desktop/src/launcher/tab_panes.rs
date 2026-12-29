//! How games side by side share a window, and the dividers the player drags between them.
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, io::Write, path::Path};

/// Between two games, in logical pixels.
const GAP: f64 = 6.;
/// Games go next to each other while each could have this width.
const READABLE: f64 = 420.;
/// A divider stops here, as width and height, while the window has the room.
const SMALLEST: [f64; 2] = [240., 160.];
const FILE: &str = "side-by-side.json";
/// All arrangements together need far less.
const MAX_BYTES: u64 = 16 * 1024;

/// Where the dividers are, as parts of the window, for each arrangement: "2/1" is two games
/// above one. The first list has those between the rows, then comes one list for each row.
/// An empty list shares evenly.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Sizes(BTreeMap<String, Vec<Vec<f64>>>);

/// A place in screen pixels: left, top, width and height.
pub type Place = [u32; 4];

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Divider {
    /// The list and the place in it, as in `Sizes`.
    pub id: String,
    /// Between games next to each other.
    pub upright: bool,
    pub place: Place,
    /// Where it is, and how far it can go.
    pub at: f64,
    pub least: f64,
    pub most: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    pub games: Vec<Place>,
    pub dividers: Vec<Divider>,
}

/// The area that the games share, below the strip.
#[derive(Clone, Copy)]
pub struct Area {
    pub top: u32,
    pub width: u32,
    pub height: u32,
    pub scale: f64,
}

/// One direction of an area, cut into parts.
struct Line {
    length: u32,
    least: u32,
    /// The middle of each divider.
    cuts: Vec<u32>,
}

impl Line {
    fn new(length: u32, parts: u32, least: f64, saved: Option<&Vec<f64>>) -> Self {
        // A window too small for that still shows every game.
        let least = (least.round() as u32).min(length / parts);
        let saved = saved.filter(|cuts| {
            cuts.len() + 1 == parts as usize && cuts.iter().all(|cut| (0. ..=1.).contains(cut)) && cuts.is_sorted()
        });
        let mut cuts: Vec<u32> = match saved {
            Some(saved) => saved
                .iter()
                .map(|cut| (cut * f64::from(length)).round() as u32)
                .collect(),
            None => (1..parts).map(|part| length * part / parts).collect(),
        };
        for (cut, before) in cuts.iter_mut().zip(1..) {
            *cut = (*cut).clamp(least * before, length - least * (parts - before));
        }
        // Now every cut has room on both sides, and only close neighbours need a push.
        for index in 1..cuts.len() {
            cuts[index] = cuts[index].max(cuts[index - 1] + least);
        }
        Self { length, least, cuts }
    }

    fn part(&self, pixels: u32) -> f64 {
        f64::from(pixels) / f64::from(self.length.max(1))
    }

    /// How far divider `index` can go before it meets the next one.
    fn range(&self, index: usize) -> (f64, f64) {
        let before = index.checked_sub(1).map_or(0, |before| self.cuts[before]);
        let after = self.cuts.get(index + 1).copied().unwrap_or(self.length);
        (self.part(before + self.least), self.part(after - self.least))
    }

    /// The start and length of each part, without the dividers.
    fn spans(&self, gap: u32) -> Vec<(u32, u32)> {
        let half = gap / 2;
        let starts = std::iter::once(0).chain(self.cuts.iter().map(|cut| cut.saturating_sub(half) + gap));
        let ends = self
            .cuts
            .iter()
            .map(|cut| cut.saturating_sub(half))
            .chain([self.length]);
        starts
            .zip(ends)
            .map(|(start, end)| (start, end.saturating_sub(start).max(1)))
            .collect()
    }
}

/// How many games each row has: next to each other while each keeps a readable width,
/// else also below each other. A short last row is filled.
fn shape(area: Area, count: usize) -> Vec<u32> {
    let count = count.max(1) as u32;
    // Four games are easier to read as two by two.
    let most = if count == 4 { 2 } else { count };
    let columns = ((f64::from(area.width) / (READABLE * area.scale)) as u32).clamp(1, most);
    (0..count.div_ceil(columns))
        .map(|row| (count - row * columns).min(columns))
        .collect()
}

fn name(shape: &[u32]) -> String {
    shape.iter().map(u32::to_string).collect::<Vec<_>>().join("/")
}

impl Sizes {
    /// The rows, then the columns of each row.
    fn lines(&self, area: Area, count: usize) -> (String, Vec<Line>) {
        let shape = shape(area, count);
        let name = name(&shape);
        let saved = self.0.get(&name);
        let [wide, high] = SMALLEST.map(|side| side * area.scale);
        let rows = Line::new(
            area.height,
            shape.len() as u32,
            high,
            saved.and_then(|lists| lists.first()),
        );
        let columns = shape
            .iter()
            .zip(1..)
            .map(|(games, list)| Line::new(area.width, *games, wide, saved.and_then(|lists| lists.get(list))));
        let lines = std::iter::once(rows).chain(columns).collect();
        (name, lines)
    }

    pub fn plan(&self, area: Area, count: usize) -> Plan {
        let gap = ((GAP * area.scale).round() as u32).max(1);
        let (_, lines) = self.lines(area, count);
        let mut plan = Plan::default();
        let mut divide = |list: usize, line: &Line, upright: bool, across: (u32, u32)| {
            for (index, cut) in line.cuts.iter().enumerate() {
                let start = cut.saturating_sub(gap / 2);
                let (least, most) = line.range(index);
                plan.dividers.push(Divider {
                    id: format!("{list}.{index}"),
                    upright,
                    place: if upright {
                        [start, across.0, gap, across.1]
                    } else {
                        [across.0, area.top + start, across.1, gap]
                    },
                    at: line.part(*cut),
                    least,
                    most,
                });
            }
        };
        divide(0, &lines[0], false, (0, area.width));
        let mut games = Vec::new();
        for ((start, height), (list, row)) in lines[0].spans(gap).into_iter().zip(lines.iter().enumerate().skip(1)) {
            let top = area.top + start;
            divide(list, row, true, (top, height));
            games.extend(
                row.spans(gap)
                    .into_iter()
                    .map(|(left, width)| [left, top, width, height]),
            );
        }
        plan.games = games;
        plan
    }

    /// Moves the divider `id` to `at`, up to its neighbours, or shares its list evenly without `at`.
    /// Returns whether there is such a divider.
    pub fn set(&mut self, area: Area, count: usize, id: &str, at: Option<f64>) -> bool {
        let (name, lines) = self.lines(area, count);
        let Some((list, index)) = id
            .split_once('.')
            .and_then(|(list, index)| Some((list.parse::<usize>().ok()?, index.parse::<usize>().ok()?)))
        else {
            return false;
        };
        let Some(line) = lines.get(list).filter(|line| index < line.cuts.len()) else {
            return false;
        };
        let cuts = match at {
            Some(at) if at.is_finite() => {
                let (least, most) = line.range(index);
                let mut cuts: Vec<f64> = line.cuts.iter().map(|cut| line.part(*cut)).collect();
                cuts[index] = at.clamp(least, most);
                cuts
            }
            Some(_) => return false,
            None => Vec::new(),
        };
        let lists = self.0.entry(name).or_default();
        lists.resize(lines.len(), Vec::new());
        lists[list] = cuts;
        true
    }

    /// What was kept last. A missing or damaged file shares evenly.
    pub fn read(directory: &Path) -> Self {
        let path = directory.join(FILE);
        let small = fs::metadata(&path).is_ok_and(|meta| meta.is_file() && meta.len() <= MAX_BYTES);
        small
            .then(|| serde_json::from_slice(&fs::read(path).ok()?).ok())
            .flatten()
            .unwrap_or_default()
    }

    /// Keeps these for the next window, and what other windows kept for other arrangements.
    pub fn keep(&self, directory: &Path) -> std::io::Result<()> {
        let mut all = Self::read(directory);
        all.0.extend(self.0.clone());
        fs::create_dir_all(directory)?;
        let mut file = tempfile::NamedTempFile::new_in(directory)?;
        file.write_all(&serde_json::to_vec(&all)?)?;
        file.persist(directory.join(FILE)).map_err(|e| e.error)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(width: u32, height: u32, scale: f64) -> Area {
        Area {
            top: 36,
            width,
            height,
            scale,
        }
    }

    fn games(sizes: &Sizes, area: Area, count: usize) -> Vec<Place> {
        sizes.plan(area, count).games
    }

    #[test]
    fn games_share_the_window_evenly_at_first() {
        let even = Sizes::default();
        assert_eq!(games(&even, area(1000, 700, 1.), 1), [[0, 36, 1000, 700]]);
        assert!(even.plan(area(1000, 700, 1.), 1).dividers.is_empty());
        assert_eq!(
            games(&even, area(1001, 700, 1.), 2),
            [[0, 36, 497, 700], [503, 36, 498, 700]]
        );
        // Too narrow for two columns, also when the display is scaled.
        assert_eq!(
            games(&even, area(700, 701, 1.), 2),
            [[0, 36, 700, 347], [0, 389, 700, 348]]
        );
        assert_eq!(games(&even, area(1001, 700, 2.), 2)[1][0], 0);
        // The last of three fills its row.
        assert_eq!(
            games(&even, area(1000, 700, 1.), 3),
            [[0, 36, 497, 347], [503, 36, 497, 347], [0, 389, 1000, 347]]
        );
        assert_eq!(games(&even, area(1300, 700, 1.), 3)[2], [869, 36, 431, 700]);
        assert_eq!(games(&even, area(2000, 700, 1.), 4)[3], [1003, 389, 997, 347]);
    }

    #[test]
    fn dividers_fill_exactly_what_the_games_leave() {
        for (width, scale) in [(1000, 1.), (1303, 1.25), (2001, 1.5), (3000, 2.)] {
            for count in 2..=4 {
                let area = area(width, 901, scale);
                let plan = Sizes::default().plan(area, count);
                let size = |place: &Place| u64::from(place[2]) * u64::from(place[3]);
                let covered: u64 = plan
                    .games
                    .iter()
                    .chain(plan.dividers.iter().map(|divider| &divider.place))
                    .map(size)
                    .sum();
                assert_eq!(covered, u64::from(width) * 901, "{width} {scale} {count}");
            }
        }
    }

    #[test]
    fn a_divider_moves_only_its_own_row_and_stops_at_the_smallest_size() {
        let mut sizes = Sizes::default();
        let area = area(1000, 700, 1.);
        assert!(sizes.set(area, 4, "1.0", Some(0.3)));
        let places = games(&sizes, area, 4);
        assert_eq!((places[0][2], places[1][0]), (297, 303));
        assert_eq!((places[2][2], places[3][0]), (497, 503));
        assert!(sizes.set(area, 4, "0.0", Some(0.6)));
        assert_eq!(games(&sizes, area, 4)[2][1], 36 + 423);
        assert!(sizes.set(area, 4, "1.0", Some(-5.)));
        assert_eq!(sizes.plan(area, 4).dividers[1].at, 0.24);
        assert!(sizes.set(area, 4, "1.0", Some(5.)));
        assert_eq!(sizes.plan(area, 4).dividers[1].at, 0.76);
        // Even again, without touching the rows.
        assert!(sizes.set(area, 4, "1.0", None));
        assert_eq!(games(&sizes, area, 4)[0], [0, 36, 497, 417]);
        for (id, at) in [
            ("1.1", Some(0.5)),
            ("3.0", None),
            ("", None),
            ("1", None),
            ("1.0", Some(f64::NAN)),
        ] {
            let before = sizes.clone();
            assert!(!sizes.set(area, 4, id, at), "{id}");
            assert_eq!(sizes, before);
        }
    }

    #[test]
    fn a_divider_does_not_push_its_neighbour() {
        let mut sizes = Sizes::default();
        let area = area(1500, 700, 1.);
        let second = sizes.plan(area, 3).dividers[1].at;
        assert!(sizes.set(area, 3, "1.0", Some(0.9)));
        let dividers = sizes.plan(area, 3).dividers;
        assert_eq!(dividers[1].at, second);
        assert_eq!(dividers[0].place[0] + 3 + 240, dividers[1].place[0] + 3);
    }

    #[test]
    fn a_smaller_window_keeps_every_game_and_gives_the_sizes_back() {
        let mut sizes = Sizes::default();
        let wide = area(3000, 700, 1.);
        for (first, second) in [(0.1, 0.2), (0.45, 0.55), (0.8, 0.9)] {
            assert!(sizes.set(wide, 3, "1.0", None));
            assert!(sizes.set(wide, 3, "1.1", Some(second)));
            assert!(sizes.set(wide, 3, "1.0", Some(first)));
            assert!(sizes.set(wide, 3, "1.1", Some(second)));
            let before = games(&sizes, wide, 3);
            for place in games(&sizes, area(1260, 700, 1.), 3) {
                assert!(place[2] >= 234, "{place:?}");
            }
            assert_eq!(games(&sizes, wide, 3), before);
        }
        for count in 1..=4 {
            for tiny in [0, 1, 7] {
                for place in games(&sizes, area(tiny, tiny, 1.), count) {
                    assert!(place[2] > 0 && place[3] > 0);
                }
            }
        }
    }

    #[test]
    fn sizes_are_kept_for_each_arrangement() {
        let folder = tempfile::tempdir().unwrap();
        let home = folder.path().join("new");
        assert_eq!(Sizes::read(&home), Sizes::default());
        let (mut two, mut four) = (Sizes::default(), Sizes::default());
        assert!(two.set(area(1000, 700, 1.), 2, "1.0", Some(0.3)));
        two.keep(&home).unwrap();
        assert_eq!(Sizes::read(&home), two);
        // Another window, which opened before that.
        assert!(four.set(area(1000, 700, 1.), 4, "0.0", Some(0.4)));
        four.keep(&home).unwrap();
        let kept = Sizes::read(&home);
        assert_eq!(kept.0.keys().collect::<Vec<_>>(), ["2", "2/2"]);
        assert_eq!(
            games(&kept, area(1000, 700, 1.), 2),
            games(&two, area(1000, 700, 1.), 2)
        );
    }

    #[test]
    fn a_damaged_file_shares_evenly() {
        let folder = tempfile::tempdir().unwrap();
        let area = area(1000, 700, 1.);
        let even = games(&Sizes::default(), area, 2);
        let long = format!("{{\"2\":[[],[0.3]]{}}}", " ".repeat(MAX_BYTES as usize));
        for text in [
            "{",
            "[]",
            r#"{"2":[[],[0.3,0.4]]}"#,
            r#"{"2":[[],[-1]]}"#,
            r#"{"2":[]}"#,
            &long,
        ] {
            fs::write(folder.path().join(FILE), text).unwrap();
            assert_eq!(games(&Sizes::read(folder.path()), area, 2), even, "{text:.30}");
        }
        fs::write(folder.path().join(FILE), r#"{"2":[[],[0.3]]}"#).unwrap();
        assert_ne!(games(&Sizes::read(folder.path()), area, 2), even);
        fs::write(folder.path().join(FILE), r#"{"3":[[],[0.9,0.2]]}"#).unwrap();
        let wide = Area { width: 1500, ..area };
        assert_eq!(
            games(&Sizes::read(folder.path()), wide, 3),
            games(&Sizes::default(), wide, 3)
        );
    }
}
