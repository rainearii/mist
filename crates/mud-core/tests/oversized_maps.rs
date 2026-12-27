//! Every map loader must answer the worst file it accepts soon and in bounded
//! memory: either a loaded map or an error, never a client that hangs.
//!
//! The files hold many tiny records, or records that all touch the same
//! thing, which is where a loader turns quadratic.

use mud_core::map::{file, json, xml, Map};
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const MIB: usize = 1 << 20;
/// More than this fails the allocation, so a broken limit ends the test and
/// not the computer.
const CEILING: usize = 3 << 30;
/// For one file, on top of the file. Debug builds take about ten times as
/// long as the client does.
const TIME: Duration = Duration::from_secs(60);

struct Counted;
static USED: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

// SAFETY: passes every call on to the system allocator unchanged, or refuses it.
unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let used = USED.fetch_add(layout.size(), Relaxed) + layout.size();
        if used > CEILING {
            USED.fetch_sub(layout.size(), Relaxed);
            return std::ptr::null_mut();
        }
        PEAK.fetch_max(used, Relaxed);
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        USED.fetch_sub(layout.size(), Relaxed);
        System.dealloc(at, layout)
    }
    unsafe fn realloc(&self, at: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let used = USED.fetch_add(size, Relaxed) + size - layout.size();
        if used > CEILING {
            USED.fetch_sub(size, Relaxed);
            return std::ptr::null_mut();
        }
        USED.fetch_sub(layout.size(), Relaxed);
        PEAK.fetch_max(used, Relaxed);
        System.realloc(at, layout, size)
    }
}

#[global_allocator]
static ALLOCATOR: Counted = Counted;

type Loader = fn(&mut Map, &[u8]) -> Result<(), String>;
const BINARY: Loader = |map, data| file::load(map, data).map(drop).map_err(|e| format!("{e:?}"));
const JSON: Loader = |map, data| json::load(map, data, "large.json").map(drop);
const XML: Loader = |map, data| xml::load(map, data).map(drop);

/// Loads `data` within the limits. `rooms` is what must then be in the map;
/// `None` for a file that must be refused, with the old map left alone.
fn check(name: &str, load: Loader, data: Vec<u8>, rooms: Option<usize>, memory: usize) {
    let size = data.len();
    let (tx, rx) = mpsc::channel();
    let start = Instant::now();
    PEAK.store(USED.load(Relaxed), Relaxed);
    let before = PEAK.load(Relaxed);
    std::thread::spawn(move || {
        let mut map = Map::new();
        map.rooms.add_room(77);
        let result = load(&mut map, &data);
        let _ = tx.send((result, map.rooms.room_count(), map.rooms.room(77).is_some()));
    });
    let (result, count, kept) = rx
        .recv_timeout(TIME)
        .unwrap_or_else(|e| panic!("{name}: no answer after {:?} ({e})", start.elapsed()));
    let used = PEAK.load(Relaxed) - before;
    let outcome = result
        .as_ref()
        .map_or_else(|e| e.chars().take(80).collect(), |()| format!("{count} rooms"));
    println!(
        "{name}: {} MiB file, {} MiB, {:.1?}: {outcome}",
        size / MIB,
        used / MIB,
        start.elapsed()
    );
    match rooms {
        Some(rooms) => assert_eq!((result.is_ok(), count), (true, rooms), "{name}: {outcome}"),
        None => assert!(result.is_err() && kept, "{name}: {outcome}"),
    }
    assert!(used <= memory, "{name}: used {} MiB", used / MIB);
}

/// A version 18 map file: the last one with few enough fixed fields.
#[derive(Default)]
struct Binary {
    names: Vec<(i32, &'static str)>,
    hashes: Vec<u8>,
    user_data: Vec<u8>,
    entries: i32,
    areas: Vec<i32>,
    rooms: Vec<u8>,
}

fn int(out: &mut Vec<u8>, value: i32) {
    out.extend(value.to_be_bytes());
}

fn text(out: &mut Vec<u8>, value: &str) {
    int(out, value.len() as i32 * 2);
    out.extend(value.encode_utf16().flat_map(u16::to_be_bytes));
}

/// A stored count, then the entries.
fn counted(out: &mut Vec<u8>, entries: &[u8], size: usize) {
    int(out, (entries.len() / size) as i32);
    out.extend(entries);
}

impl Binary {
    fn room(&mut self, id: i32, area: i32, exits: [i32; 12]) {
        let out = &mut self.rooms;
        for value in [id, area, 0, 0, 0].into_iter().chain(exits).chain([0, 1]) {
            int(out, value);
        }
        text(out, "");
        out.push(0); // locked
        int(out, 0); // special exits
        out.push(0); // symbol
        out.extend([0; 4 * 9]); // user data, custom lines, locks, stubs, weights, doors
    }

    fn bytes(self) -> Vec<u8> {
        let mut out = Vec::new();
        int(&mut out, 18);
        int(&mut out, 0); // colours
        int(&mut out, self.names.len() as i32);
        for (id, name) in self.names {
            int(&mut out, id);
            text(&mut out, name);
        }
        int(&mut out, 0); // custom colours
        counted(&mut out, &self.hashes, 16);
        int(&mut out, self.entries);
        out.extend(self.user_data);
        int(&mut out, self.areas.len() as i32);
        for id in self.areas {
            int(&mut out, id);
            out.extend([0; 4 * 3 + 1 + 4 * 6 + 8 * 3 + 4 * 4 + 8 * 3 + 1 + 4 + 4]);
        }
        out.extend([0; 4 * 2]); // player rooms, labels
        out.extend(self.rooms);
        out
    }
}

/// The most rooms any loader accepts.
const ROOMS: i32 = 100_000;

fn binary_maps() {
    let map = |fill: fn(&mut Binary)| {
        let mut map = Binary::default();
        fill(&mut map);
        map.bytes()
    };
    let rooms = Some(ROOMS as usize);
    let one_place = map(|m| (1..=ROOMS).for_each(|id| m.room(id, 1, [1; 12])));
    check("binary, all exits to one room", BINARY, one_place, rooms, 512 * MIB);
    let bad_ids = map(|m| (0..ROOMS).for_each(|id| m.room(-id, -(id % 9_000), [-id; 12])));
    // A message for each of 1.2 million exits.
    check("binary, bad room and area ids", BINARY, bad_ids, rooms, 768 * MIB);
    let one_each = map(|m| (1..=ROOMS).for_each(|id| m.room(id, id, [-1; 12])));
    check("binary, an area for each room", BINARY, one_each, None, 512 * MIB);
    let one_id = map(|m| (0..ROOMS).for_each(|_| m.room(5, 5, [9; 12])));
    check("binary, one room id", BINARY, one_id, Some(1), 512 * MIB);
    let too_many = map(|m| (1..=ROOMS + 1).for_each(|id| m.room(id, 1, [-1; 12])));
    check("binary, too many rooms", BINARY, too_many, None, 512 * MIB);
    let areas = map(|m| {
        m.names = (1..=10_000).map(|id| (id, "Pier")).collect();
        m.areas = (-5_000..=5_000).collect();
        m.room(1, 1, [-1; 12]);
    });
    check("binary, areas with one name", BINARY, areas, Some(1), 64 * MIB);
    let hashes = map(|m| {
        for i in 0..1_000_000 {
            text(&mut m.hashes, &format!("{:04}", i % 10_000));
            int(&mut m.hashes, i);
        }
        m.room(1, 1, [-1; 12]);
    });
    check("binary, hashes", BINARY, hashes, Some(1), 512 * MIB);
    // Memory and time follow the size of these two, so a part of the size that
    // is allowed is enough.
    let entries = map(|m| {
        m.entries = 8 * MIB as i32;
        m.user_data = vec![0; 64 * MIB];
    });
    check("binary, empty entries", BINARY, entries, Some(0), 64 * MIB);
    let names = map(|m| {
        m.entries = 2 * MIB as i32;
        for i in 0..m.entries as u32 {
            int(&mut m.user_data, 4);
            m.user_data
                .extend(((0x100 + i / 0xd000) << 16 | (i % 0xd000)).to_be_bytes());
            int(&mut m.user_data, 0);
        }
    });
    check("binary, small entries", BINARY, names, Some(0), 512 * MIB);
    // A count that the file cannot hold.
    let mut cut = map(|_| ());
    cut[4..8].fill(0xff);
    check("binary, false count", BINARY, cut, None, 64 * MIB);
    check("binary, too large", BINARY, vec![0; 256 * MIB + 1], None, 64 * MIB);
}

/// `head`, `count` items made by `item` with commas between, `tail`.
fn listed(head: &str, count: usize, item: impl Fn(usize) -> String, tail: &str) -> Vec<u8> {
    let mut out = head.to_owned();
    for i in 0..count {
        if i > 0 {
            out.push(',');
        }
        out += &item(i);
    }
    (out + tail).into_bytes()
}

fn json_maps() {
    const HEAD: &str = r#"{"formatVersion":1,"areas":[{"id":1,"name":"Pier","rooms":["#;
    let rooms = |count: usize, item: fn(usize) -> String| listed(HEAD, count, item, "]}]}");
    let all = ROOMS as usize;
    let one_place = rooms(all, |i| {
        format!(r#"{{"id":{},"exits":[{{"name":"north","exitId":1}}]}}"#, i + 1)
    });
    check("json, all exits to one room", JSON, one_place, Some(all), 1024 * MIB);
    let bad_ids = rooms(all, |i| format!(r#"{{"id":-{i}}}"#));
    check("json, bad room ids", JSON, bad_ids, Some(all), 1024 * MIB);
    check(
        "json, one room id",
        JSON,
        rooms(all, |_| "{}".into()),
        Some(1),
        1024 * MIB,
    );
    check(
        "json, too many rooms",
        JSON,
        rooms(all + 1, |_| "0".into()),
        None,
        256 * MIB,
    );
    let areas = |count, item: fn(usize) -> String| listed(r#"{"formatVersion":1,"areas":["#, count, item, "]}");
    let unnamed = areas(10_000, |i| format!(r#"{{"id":{i}}}"#));
    check("json, unnamed areas", JSON, unnamed, Some(0), 64 * MIB);
    check(
        "json, too many areas",
        JSON,
        areas(20_000, |_| "0".into()),
        None,
        64 * MIB,
    );
    let objects = areas(4_000_000, |_| r#"{"":0}"#.into());
    check("json, tiny objects", JSON, objects, None, 64 * MIB);
    let label = "A".repeat(180 * MIB);
    let picture = format!(r#"{{"formatVersion":1,"areas":[{{"id":1,"labels":[{{"id":1,"image":["{label}"]}}]}}]}}"#);
    check(
        "json, one huge picture",
        JSON,
        picture.into_bytes(),
        Some(0),
        1024 * MIB,
    );
    let deep = [b"[".repeat(MIB), b"]".repeat(MIB)].concat();
    check("json, deep", JSON, deep, None, 64 * MIB);
    check("json, too large", JSON, vec![b' '; 192 * MIB + 1], None, 64 * MIB);
}

fn xml_maps() {
    let map = |rooms: String| format!("<map><rooms>{rooms}</rooms></map>").into_bytes();
    let all = ROOMS as usize;
    let each = |count: usize, item: fn(usize) -> String| map((1..=count).map(item).collect());
    let one_place = each(all, |i| {
        format!("<room id='{i}' area='1'><exit direction='north' target='1'/></room>")
    });
    check("xml, all exits to one room", XML, one_place, Some(all), 512 * MIB);
    let areas = each(10_000, |i| format!("<room id='{i}' area='{i}'/>"));
    check("xml, unnamed areas", XML, areas, Some(10_000), 128 * MIB);
    let too_many_areas = each(all, |i| format!("<room id='{i}' area='{i}'/>"));
    check("xml, too many areas", XML, too_many_areas, None, 512 * MIB);
    let too_many = each(all + 1, |i| format!("<room id='{i}'/>"));
    check("xml, too many rooms", XML, too_many, None, 512 * MIB);
    check(
        "xml, tiny elements",
        XML,
        map("<a/>".repeat(8_000_000)),
        None,
        512 * MIB,
    );
    let names: String = (0..20_000).map(|i| format!(" xmlns:a{i}='u'")).collect();
    let spaces = format!("<map{names}>{}</map>", "<a xmlns='u'/>".repeat(20_000));
    check("xml, namespaces", XML, spaces.into_bytes(), None, 64 * MIB);
    let entity = |i: usize| format!("<!ENTITY e{} '{}'>", i + 1, format!("&e{i};").repeat(50));
    let entities: String = (0..20).map(entity).collect();
    let bomb = format!("<!DOCTYPE map [<!ENTITY e0 'pier'>{entities}]><map>&e20;</map>");
    check("xml, entities", XML, bomb.into_bytes(), None, 64 * MIB);
    check("xml, deep", XML, "<map>".repeat(6 * MIB).into_bytes(), None, 512 * MIB);
    check("xml, too large", XML, vec![b' '; 32 * MIB + 1], None, 64 * MIB);
}

/// One test: the memory is counted for the whole program.
#[test]
fn every_loader_answers_oversized_maps_soon() {
    binary_maps();
    json_maps();
    xml_maps();
}
