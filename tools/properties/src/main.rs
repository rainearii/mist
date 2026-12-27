//! Exercise the production decoders on generated inputs. No sockets, extraction or script execution.
mod formats;
#[allow(dead_code)]
#[path = "../../../crates/mud-client/src/snapshot_format.rs"]
mod snapshot_format;
use flate2::{write::ZlibEncoder, Compression};
use mud_core::{
    map::{self, Map},
    mxp::Mxp,
    TBuffer,
};
use mud_lua::{json, profile::Profile};
use mud_net::{Decoder, Event};
use mud_package::Package;
use proptest::{
    prelude::*,
    test_runner::{Config, RngSeed, TestRunner},
};
use std::{
    io::{Cursor, Write},
    time::{Duration, Instant},
};
use zip::{write::SimpleFileOptions, ZipWriter};

fn telnet(input: &[u8]) {
    fn decode(input: &[u8], chunk: usize) -> Option<Vec<Event>> {
        let mut d = Decoder::default();
        let mut out = Vec::new();
        for part in input.chunks(chunk) {
            for event in d.feed(part).ok()? {
                if let (Some(Event::Data(previous)), Event::Data(next)) = (out.last_mut(), &event) {
                    previous.extend_from_slice(next);
                } else {
                    out.push(event)
                }
            }
        }
        Some(out)
    }
    let mut data = Vec::new();
    for pair in input.as_chunks::<2>().0 {
        data.extend([255, 251 + (pair[0] % 4), pair[1]]);
    }
    data.extend(input);
    assert_eq!(decode(&data, usize::MAX), decode(&data, 1));
}

fn text(input: &[u8]) {
    let mut fast = TBuffer::new();
    let mut slow = TBuffer::new();
    let mut pipeline = fast.ingest_pipeline().unwrap();
    let data = [
        b"\x1b[31mred\n".as_slice(),
        "🌐\n".as_bytes(),
        input,
        b"\n\x1b]8;;https://example.invalid\x07link\x1b]8;;\x07\n",
    ]
    .concat();
    let mut rest = data.as_slice();
    for row in data.split_inclusive(|&b| b == 10) {
        let Some(prediction) = pipeline.predict(row) else { break };
        let line = fast.accept_prediction(prediction).unwrap();
        fast.commit_decoded(line, &mut |_, _| {});
        rest = &rest[row.len()..];
    }
    fast.feed_text_with(rest, &mut |_, _| {});
    for byte in data.chunks(1) {
        slow.feed_text_with(byte, &mut |_, _| {})
    }
    assert_eq!(fast.pending_units(), slow.pending_units());
    // OSC 8 handles are unique across buffers. Compare the resolved content.
    let compare = |a: &[mud_core::TChar], b: &[mud_core::TChar]| {
        assert_eq!(a.len(), b.len());
        for (left, right) in a.iter().zip(b) {
            let mut normalized = *left;
            assert_eq!(left.uri_hint == 0, right.uri_hint == 0);
            assert_eq!(fast.uri_hint(left.uri_hint), slow.uri_hint(right.uri_hint));
            normalized.uri_hint = right.uri_hint;
            assert_eq!(normalized, *right);
        }
    };
    compare(fast.pending_format(), slow.pending_format());
    assert_eq!(fast.lines.len(), slow.lines.len());
    for (a, b) in fast.lines.iter().zip(&slow.lines) {
        assert_eq!(a.text, b.text);
        compare(&a.format, &b.format);
        assert_eq!(a.prompt, b.prompt);
    }
}

fn mxp(input: &[u8]) {
    let mut buf = TBuffer::new();
    let mut mxp = Mxp::default();
    let data = [b"\x1b[1z<SEND HREF=\"look\">".as_slice(), input, b"</SEND> &amp;\n"].concat();
    for part in data.chunks(7) {
        for (row, _) in buf.decode_mxp(part, false, &mut mxp) {
            assert_eq!(row.text.len(), row.format.len());
        }
    }
    buf.flush_mxp(&mut mxp);
    assert_eq!(buf.pending_units().len(), buf.pending_format().len());
}

fn protocols(input: &[u8]) {
    let lua = mlua::Lua::new();
    let profile = Profile::new("test", ".");
    profile.register(&lua).unwrap();
    let state = &profile.automation;
    let _ = json::receive_gmcp(&lua, state, input);
    let _ = json::receive_gmcp(&lua, state, &[b"Char.Status ".as_slice(), input].concat());
    let frame = [b"\x01ROOM\x02".as_slice(), input].concat();
    for bytes in [input, &frame] {
        let _ = json::receive_msdp(&lua, state, bytes);
        let _ = json::receive_mssp(&lua, state, bytes);
    }
}

fn compressed(data: &[u8]) -> Vec<u8> {
    let mut stream = ZlibEncoder::new(vec![255, 251, 86, 255, 250, 86, 255, 240], Compression::fast());
    stream.write_all(data).unwrap();
    stream.finish().unwrap()
}
fn mccp(input: &[u8]) {
    let plaintext = mud_net::telnet::escape_iac(input);
    let encoded = compressed(&plaintext);
    let mut seen = Vec::new();
    Decoder::default()
        .feed_observed(&encoded, |part| seen.extend_from_slice(part))
        .unwrap();
    assert_eq!(&seen[8..], plaintext);
    let _ = Decoder::default().feed(&[&encoded[..8], input].concat());
}

fn mutate(mut sample: Vec<u8>, input: &[u8]) -> Vec<u8> {
    let len = sample.len();
    for changes in input.as_chunks::<3>().0.iter().take(8) {
        let i = u16::from_le_bytes([changes[0], changes[1]]) as usize % len;
        sample[i] = changes[2];
    }
    sample
}
fn maps(input: &[u8]) {
    let mut original = Map::new();
    original.rooms.add_room(1);
    let binary = mutate(map::file::save(&original, 0).unwrap(), input);
    let json = mutate(map::json::save(&original).into_bytes(), input);
    for data in [input, &binary] {
        let _ = map::file::load(&mut Map::new(), data);
    }
    for data in [input, &json] {
        let _ = map::json::load(&mut Map::new(), data, "test");
    }
}
fn package(input: &[u8]) {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    zip.start_file("test.xml", SimpleFileOptions::default()).unwrap();
    zip.write_all(b"<MudletPackage>").unwrap();
    zip.write_all(input).unwrap();
    zip.write_all(b"</MudletPackage>").unwrap();
    let data = zip.finish().unwrap().into_inner();
    let _ = Package::from_bytes(input);
    let _ = Package::from_bytes(&data);
    let _ = Package::from_bytes(&mutate(data, input));
}
fn main() {
    let mut args = std::env::args().skip(1);
    let target = args.next().unwrap();
    let seconds = args.next().unwrap().parse::<u64>().unwrap();
    let seed = match std::env::var("MIST_SEED") {
        Ok(value) => value.parse::<u64>().expect("MIST_SEED must be an unsigned decimal u64"),
        Err(std::env::VarError::NotPresent) => getrandom::u64().expect("cannot seed property tests"),
        Err(_) => panic!("MIST_SEED must be an unsigned decimal u64"),
    };
    eprintln!("MIST_SEED={seed}");
    let check: fn(&[u8]) = match target.as_str() {
        "telnet" => telnet,
        "text" => text,
        "mxp" => mxp,
        "protocols" => protocols,
        "mccp" => {
            let error = Decoder::default()
                .feed(&compressed(&vec![b'x'; 8 * 1024 * 1024 + 1]))
                .unwrap_err();
            assert!(error.to_string().contains("exceeded 8 MiB"));
            mccp
        }
        "maps" => maps,
        "package" => package,
        "map-xml" => formats::map_xml,
        "structured-map" => formats::structured_map,
        "package-xml" => formats::package_xml,
        "package-large" => formats::package_large,
        "tar-gzip" => formats::tar_gzip,
        "automation" => formats::automation,
        "snapshot" => formats::snapshot,
        "label-png" => formats::label_png,
        _ => panic!("unknown target"),
    };
    let strategy = prop_oneof![
        proptest::collection::vec(any::<u8>(), 0..512),
        proptest::collection::vec(
            prop::sample::select(b"\x01\x02\x03\x04\x05\x06\xff\x1b[]\x07\n\r;:8<abc/> &{}1234\"".to_vec()),
            0..128
        )
    ];
    let start = Instant::now();
    let mut count = 0;
    loop {
        let mut runner = TestRunner::new(Config {
            cases: 32,
            rng_seed: RngSeed::Fixed(seed.wrapping_add(count)),
            failure_persistence: None,
            ..Config::default()
        });
        runner
            .run(&strategy, |bytes| {
                check(&bytes);
                Ok(())
            })
            .unwrap();
        count += 32;
        if start.elapsed() >= Duration::from_secs(seconds) {
            break;
        }
    }
    println!("{target} {count} cases in {:?}", start.elapsed());
}
