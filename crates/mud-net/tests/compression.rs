use flate2::{write::ZlibEncoder, Compression};
use mud_net::{command_bytes, Decoder, Event};
use std::io::{ErrorKind, Write};

const START: &[u8] = b"\xff\xfb\x56\xff\xfa\x56\xff\xf0";

fn packet(text: &[u8]) -> Vec<u8> {
    let mut z = ZlibEncoder::new(START.to_vec(), Compression::fast());
    z.write_all(text).unwrap();
    z.finish().unwrap()
}

fn text(events: Vec<Event>) -> Vec<u8> {
    events
        .into_iter()
        .filter_map(|e| match e {
            Event::Data(data) => Some(data),
            _ => None,
        })
        .flatten()
        .collect()
}

#[test]
fn every_split_including_zlib_end_and_following_plain_data() {
    let mut wire = packet(b"a\xff\xffhello\xff\xf9");
    wire.extend_from_slice(b"again");
    for split in 0..=wire.len() {
        let mut decoder = Decoder::default();
        let mut events = decoder.feed(&wire[..split]).unwrap();
        events.extend(decoder.feed(&wire[split..]).unwrap());
        assert_eq!(events[0], Event::Send(vec![255, 253, 86]));
        assert_eq!(events[1], Event::StartCompression);
        assert!(events.contains(&Event::GoAhead));
        assert_eq!(text(events), b"a\xffhelloagain", "split {split}");
        assert!(!decoder.compressed());
    }
}

#[test]
fn inflate_across_output_buffers_and_byte_reads() {
    let data = vec![b'x'; 98304];
    let mut decoder = Decoder::default();
    let mut result = Vec::new();
    for byte in packet(&data) {
        result.extend(text(decoder.feed(&[byte]).unwrap()));
    }
    assert_eq!(result, data);
    assert!(!decoder.compressed());
}

#[test]
fn invalid_zlib_and_nested_compression_are_errors() {
    for data in [[START, b"not zlib"].concat(), packet(START)] {
        assert_eq!(
            Decoder::default().feed(&data).unwrap_err().kind(),
            ErrorKind::InvalidData
        );
    }
}

#[test]
fn command_endings_are_not_duplicated() {
    assert_eq!(command_bytes("\n", false), b"\r\n");
    assert_eq!(command_bytes("look\r\n", true), b"look\n");
}

const LEGACY: &[u8] = b"\xff\xfb\x55\xff\xfa\x55\xfb\xf0";

#[test]
fn legacy_marker_and_inflated_replay_survive_every_read_boundary() {
    let wire = [LEGACY, &packet(b"old\xff\xffmud\xff\xf9")[START.len()..], b"tail"].concat();
    for split in 0..=wire.len() {
        let mut decoder = Decoder::default();
        let mut recording = Vec::new();
        let mut events = Vec::new();
        for input in [&wire[..split], &wire[split..]] {
            events.extend(
                decoder
                    .feed_observed(input, |b| recording.extend_from_slice(b))
                    .unwrap(),
            );
        }
        assert_eq!(events[0], Event::Send(vec![255, 253, 85]));
        assert_eq!(events[1], Event::StartCompression);
        assert!(events.contains(&Event::GoAhead));
        assert_eq!(text(events), b"old\xffmudtail");
        assert!(!decoder.compressed());
        let mut playback = Decoder::default();
        playback.telnet.allow_mccp2 = false;
        let mut replayed = vec![];
        for b in recording {
            replayed.extend(playback.feed(&[b]).unwrap());
        }
        assert!(!replayed.contains(&Event::StartCompression));
        assert_eq!(text(replayed), b"old\xffmudtail");
    }
}

#[test]
fn legacy_compression_requires_negotiation_and_yields_to_version_two() {
    let mut decoder = Decoder::default();
    assert!(decoder.feed(&LEGACY[3..]).unwrap().is_empty());
    decoder.feed(&START[..3]).unwrap();
    assert_eq!(decoder.feed(LEGACY).unwrap(), [Event::Send(vec![255, 254, 85])]);
    decoder.feed(&[255, 252, 86]).unwrap();
    assert_eq!(decoder.feed(&LEGACY[..3]).unwrap(), [Event::Send(vec![255, 253, 85])]);
    decoder.feed(&[255, 252, 85]).unwrap();
    assert!(decoder.feed(&LEGACY[3..]).unwrap().is_empty());
    assert_eq!(text(decoder.feed(b"plain").unwrap()), b"plain");
    let mut nested = LEGACY.to_vec();
    nested.extend(&packet(LEGACY)[START.len()..]);
    assert_eq!(decoder.feed(&nested).unwrap_err().kind(), ErrorKind::InvalidData);
}

#[test]
fn steps_hand_over_a_burst_in_bounded_parts() {
    let lines = b"\n".repeat(3 << 20);
    let packets = [b"\xff\xfb\xc9".as_slice(), &b"\xff\xfa\xc9A.B 1\xff\xf0".repeat(40_000)].concat();
    for (data, plain) in [(&lines, true), (&packets, false)] {
        let mut wire = packet(data);
        wire.extend_from_slice(b"after");
        let mut expected = Vec::new();
        let mut decoder = Decoder::default();
        decoder.telnet.allow_gmcp = true;
        // In reads small enough to need no steps.
        for part in wire.chunks(64) {
            expected.extend(decoder.feed(part).unwrap());
        }
        let mut decoder = Decoder::default();
        decoder.telnet.allow_gmcp = true;
        let (mut events, mut seen, mut steps) = (Vec::new(), Vec::new(), 0);
        let mut input = wire.as_slice();
        loop {
            let before = seen.len();
            let step = decoder.feed_step(input, |bytes| seen.extend_from_slice(bytes)).unwrap();
            assert!(seen.len() - before <= 128 * 1024, "{} bytes", seen.len() - before);
            assert!(step.len() <= 8192, "{} events", step.len());
            events.extend(step);
            steps += 1;
            input = &[];
            if !decoder.pending() {
                break;
            }
        }
        assert!(steps > 10, "{steps}");
        assert!(seen.ends_with(b"after") && !decoder.compressed());
        if plain {
            assert_eq!(text(events), text(expected));
        } else {
            assert_eq!(events.len(), expected.len());
        }
    }
}

#[test]
fn the_limit_for_one_read_counts_all_its_steps() {
    let mut decoder = Decoder::default();
    let wire = packet(&vec![b'x'; 9 << 20]);
    let mut result = decoder.feed_step(&wire, |_| {});
    while result.is_ok() && decoder.pending() {
        result = decoder.feed_step(&[], |_| {});
    }
    assert_eq!(result.unwrap_err().kind(), ErrorKind::InvalidData);
    // Each read has its own.
    let mut decoder = Decoder::default();
    for part in packet(&vec![b'x'; 9 << 20]).chunks(1024) {
        decoder.feed_step(part, |_| {}).unwrap();
        while decoder.pending() {
            decoder.feed_step(&[], |_| {}).unwrap();
        }
    }
}
