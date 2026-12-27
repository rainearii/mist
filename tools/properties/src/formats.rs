//! Start from valid containers as well as raw inputs, so mutations reach
//! inner parsers. No generated Lua is invoked and archives stay packed.
use super::{mutate, snapshot_format};
use flate2::{write::GzEncoder, Compression};
use mud_core::{
    map::{self, CustomLine, LineStyle, Map, MapLabel},
    Color,
};
use mud_lua::automation::Automation;
use mud_package::Package;
use std::io::{Cursor, Seek, Write};
use zip::{write::SimpleFileOptions, ZipWriter};

const XML: &[u8] = br#"<MudletPackage><ScriptPackage><Script isActive="no"><name>test</name><script>return 1</script></Script></ScriptPackage></MudletPackage>"#;

pub fn package_xml(input: &[u8]) {
    Package::from_xml("sample", XML).unwrap();
    for bytes in [input, &mutate(XML.to_vec(), input)] {
        let _ = Package::from_xml("sample", bytes);
    }
}

fn zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
    for &(name, bytes) in entries {
        archive.start_file(name, SimpleFileOptions::default()).unwrap();
        archive.write_all(bytes).unwrap();
    }
    archive.finish().unwrap().into_inner()
}

pub fn package_large(input: &[u8]) {
    fn read(bytes: &[u8]) -> std::io::Result<Package> {
        // from_large checks file metadata and seeks for lazy PNG reads.
        // The anonymous file disappears when its last handle closes.
        let mut file = tempfile::tempfile()?;
        file.write_all(bytes)?;
        file.rewind()?;
        Package::from_large(file)
    }
    let image = png(input);
    let archive = zip(&[("sample.xml", XML), ("icon.png", &image)]);
    let package = read(&archive).unwrap();
    assert_eq!(package.lazy.unwrap().read("icon.png").unwrap(), image);
    for data in [input, &mutate(archive, input)] {
        if let Ok(Some(lazy)) = read(data).map(|p| p.lazy) {
            let _ = lazy.read("icon.png");
        }
    }
}

pub fn tar_gzip(input: &[u8]) {
    // The production reader accepts tar.gz attachments only through the
    // migrated forum package format, never as a standalone package.
    const CONFIG: &[u8] = b"mpackage = [[sample]]\ndescription = [[This package was originally shared on the [Mudlet Forums] and listed on packages.mudlet.org]]";
    let forum = |data: &[u8]| Package::from_bytes(&zip(&[("config.lua", CONFIG), ("package.xml", data)]));
    let gzip = |bytes: &[u8]| {
        let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(bytes).unwrap();
        encoder.finish().unwrap()
    };
    let mut tar = tar::Builder::new(Vec::new());
    for (name, bytes) in [("sample.xml", XML), ("resource.bin", input)] {
        let mut header = tar::Header::new_ustar();
        header.set_size(bytes.len() as u64);
        header.set_mode(0o600);
        header.set_cksum();
        tar.append_data(&mut header, name, bytes).unwrap();
    }
    let bytes = tar.into_inner().unwrap();
    let compressed = gzip(&bytes);
    assert_eq!(forum(&compressed).unwrap().files["resource.bin"], input);
    let _ = forum(&mutate(compressed, input));
    let _ = forum(&gzip(&mutate(bytes, input)));
    let _ = forum(&gzip(input));
}

pub fn automation(input: &[u8]) {
    let lua = mlua::Lua::new();
    let sample = br#"{"version":1,"aliases":[],"triggers":[],"timers":[],"scripts":[{"name":"test","enabled":true,"source":"error('must not run')","data":null}]}"#;
    let mut state = Automation::new();
    state.import_named(&lua, sample).unwrap();
    let saved = state.export_named().unwrap();
    Automation::new().import_named(&lua, &saved).unwrap();
    for bytes in [input, &mutate(saved, input)] {
        let _ = Automation::new().import_named(&lua, bytes);
    }
}

pub fn snapshot(input: &[u8]) {
    let sample = br#"{"version":1,"console":{"family":"mono","points":12,"borders":[0,0,0,0],"wrap":80,"indent":2,"hanging_indent":0},"config":{},"automation":{"version":1,"aliases":[],"timers":[],"triggers":[]}}"#;
    snapshot_format::checked_snapshot(sample, None).unwrap();
    for bytes in [input, &mutate(sample.to_vec(), input)] {
        let _ = snapshot_format::checked_snapshot(bytes, None);
    }
}

fn png(input: &[u8]) -> Vec<u8> {
    let mut data = Vec::new();
    let mut pixels = [0; 64];
    let n = input.len().min(pixels.len());
    pixels[..n].copy_from_slice(&input[..n]);
    let mut encoder = png::Encoder::new(&mut data, 8, 8);
    encoder.set_color(png::ColorType::Grayscale);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header().unwrap().write_image_data(&pixels).unwrap();
    data
}

pub fn label_png(input: &[u8]) {
    let mut image = png(input);
    assert!(map::valid_label_png(&image) && map::valid_icon_png(&image));
    for bytes in [input, &mutate(image.clone(), input)] {
        assert!(!map::valid_icon_png(bytes) || map::valid_label_png(bytes));
        let _ = map::valid_label_png(bytes);
    }
    image.push(0);
    assert!(!map::valid_label_png(&image));
}

pub fn map_xml(input: &[u8]) {
    let x = input.first().copied().unwrap_or_default();
    let sample = format!(
        r#"<map><areas><area id="1" name="A"/></areas>
        <environments><environment id="1" color="{x}"/></environments>
        <rooms><room id="1" area="1" title="Entry" environment="1">
        <coord x="{x}" y="-10" z="0"/><exit direction="north" target="2" door="1"/>
        <features><feature type="bank"/></features></room>
        <room id="2" area="1"><exit special="1" command="return" target="1"/></room>
        </rooms></map>"#
    );
    let mut map = Map::new();
    map::xml::load(&mut map, sample.as_bytes()).unwrap();
    assert_eq!(map.rooms.room_count(), 2);
    assert_eq!(map.rooms.room(1).unwrap().exit(map::DIR_NORTH), 2);
    for bytes in [input, &mutate(sample.into_bytes(), input)] {
        let _ = map::xml::load(&mut Map::new(), bytes);
    }
}

pub fn structured_map(input: &[u8]) {
    let byte = |i: usize| input.get(i % input.len().max(1)).copied().unwrap_or(0);
    let count = 32 + i32::from(byte(0) % 97);
    let areas = 2 + i32::from(byte(1) % 7);
    let mut original = Map::new();
    let db = &mut original.rooms;
    let image = png(input);
    for id in 1..=areas {
        assert!(db.add_area_with_name(id, &format!("Area {id}")));
    }
    for id in 1..=count {
        assert!(db.add_room(id));
        assert!(db.set_room_area(id, 1 + id % areas));
        let seed = byte(id as usize);
        let x = match id {
            1 => i32::MIN,
            2 => i32::MAX,
            _ => i32::from(seed) - 128,
        };
        assert!(db.set_room_coordinates(id, x, !x, id % 5 - 2));
    }
    for id in 1..=count {
        assert!(db.set_exit(id, 1 + id % count, map::DIR_NORTH));
        if id % 4 == 1 {
            let line = CustomLine {
                points: vec![(f64::from(id), -0.5), (0.25, f64::from(byte(id as usize)))],
                color: Color::BLACK,
                style: LineStyle::Dash,
                arrow: id % 8 == 1,
            };
            assert!(db.set_custom_line(id, "n", Some(line)));
        }
    }
    for id in 1..=areas {
        let area = db.area_mut(id).unwrap();
        // Bypass the editing API's cycle check to exercise both importers'
        // repair of malformed on-disk parent references.
        area.is_zone = true;
        area.zone_area_ref = 1 + id % areas;
        area.labels.insert(
            1,
            MapLabel {
                pos: (id as f32, 2., 0.),
                size: (2., 3.),
                pix: image.clone(),
                ..MapLabel::default()
            },
        );
    }
    let binary = map::file::save(&original, 0).unwrap();
    let json = map::json::save(&original).into_bytes();
    let mut from_binary = Map::new();
    let mut from_json = Map::new();
    map::file::load(&mut from_binary, &binary).unwrap();
    map::json::load(&mut from_json, &json, "test").unwrap();
    for db in [&from_binary.rooms, &from_json.rooms] {
        assert_eq!(db.room_count(), count as usize);
        assert_eq!(db.area_parent(1), None);
        assert_eq!(db.room(1).unwrap().x(), i32::MIN);
        assert_eq!(db.room(2).unwrap().x(), i32::MAX);
        assert!(db.room(1).unwrap().custom_lines().contains_key("n"));
        assert!(db.area(1).unwrap().labels.values().any(|label| label.pix == image));
    }
    let _ = map::file::load(&mut Map::new(), &mutate(binary, input));
    let _ = map::json::load(&mut Map::new(), &mutate(json, input), "test");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_seeds_reach_the_inner_readers() {
        for check in [
            package_xml,
            package_large,
            tar_gzip,
            automation,
            snapshot,
            label_png,
            map_xml,
            structured_map,
        ] {
            check(&[]);
            check(b"\xff\x00\x01\x03\x04\x05");
        }
    }
}
