// Ported from Mudlet src/TMap.cpp (exportTargetProblem, areaExportProblem) at
// e78d575.
// Copyright (C) 2008-2013 by Heiko Koehn, 2014-2017 by Ahmed Charles,
// 2014-2024, 2026 by Stephen Lyons. GPL-2.0-or-later upstream; this port
// GPL-3.0-or-later.

//! Headless PNG counterpart of TMapPainter::exportArea. Share the same
//! world bounds across floors so stacked images align, with north at top.
use super::{unit_vector, Map, Room, DIR_DOWN, DIR_NORTH, DIR_OUT, DIR_UP};
use std::{
    collections::BTreeMap,
    io::{self, Error},
    path::Path,
};
use tempfile::NamedTempFile;

type Rgb = [u8; 3];
type Point = (i32, i32);
const BG: Rgb = [16, 30, 40];
const LINK: Rgb = [124, 157, 178];
const LOCK: Rgb = [238, 140, 90];

struct Canvas {
    width: i32,
    height: i32,
    cell: i32,
    data: Vec<u8>,
    budget: usize,
    label_budget: usize,
    skipped_labels: usize,
}

impl Canvas {
    fn square(&mut self, (x, y): Point, r: i32, color: Rgb) {
        // Centers are always within the bounds, with at least two cells of padding.
        for row in y - r..=y + r {
            let start = ((row * self.width + x - r) * 3) as usize;
            self.data[start..start + ((2 * r + 1) * 3) as usize]
                .as_chunks_mut::<3>()
                .0
                .fill(color);
        }
    }

    fn line(&mut self, (x, y): Point, (u, v): Point, color: Rgb) -> io::Result<()> {
        let steps = (x - u).abs().max((y - v).abs()).max(1);
        let r = (self.cell / 36).max(1);
        self.charge((steps * (2 * r + 1).pow(2)) as usize)?;
        for i in 0..=steps {
            self.square((x + (u - x) * i / steps, y + (v - y) * i / steps), r, color);
        }
        Ok(())
    }

    fn charge(&mut self, cost: usize) -> io::Result<()> {
        self.budget = self
            .budget
            .checked_sub(cost)
            .ok_or_else(|| Error::other("too many overlapping rooms or exits"))?;
        Ok(())
    }

    fn room(&mut self, map: &Map, room: &Room, center: Point) -> io::Result<()> {
        let size = self.cell / 3;
        self.charge((self.cell * self.cell * 2) as usize)?;
        let (x, y) = center;
        let (color, _) = map.environment_color(room.environment);
        let border = if room.is_locked() { LOCK } else { [146, 190, 200] };
        if Some(room.id()) == map.player_room {
            self.square(center, size + (self.cell / 15).max(2), [255, 223, 106]);
        }
        self.square(center, size, border);
        self.square(center, size - (self.cell / 38).max(1), [color.r, color.g, color.b]);
        let ink = if 299 * u32::from(color.r) + 587 * u32::from(color.g) + 114 * u32::from(color.b) > 145000 {
            BG
        } else {
            [255; 3]
        };
        // Compact decimal room IDs when they fit, preserving the player's outline.
        let id = room.id().to_string();
        let scale = ((size * 2 - 6) / (4 * id.len() as i32 - 1))
            .min((size * 2 - 6) / 5)
            .min(4);
        if scale >= 2 {
            const DIGITS: [u16; 10] = [
                0o75557, 0o26227, 0o71747, 0o71717, 0o55711, 0o74717, 0o74757, 0o71111, 0o75757, 0o75717,
            ];
            let left = x - (4 * id.len() as i32 - 1) * scale / 2;
            for (i, digit) in id.bytes().enumerate() {
                let Some(&bits) = DIGITS.get(digit.wrapping_sub(b'0') as usize) else {
                    continue;
                };
                for j in 0..15 {
                    if bits & (1 << (14 - j)) == 0 {
                        continue;
                    }
                    for dy in 0..scale {
                        for dx in 0..scale {
                            self.square(
                                (
                                    left + (4 * i as i32 + j % 3) * scale + dx,
                                    y - 5 * scale / 2 + (j / 3) * scale + dy,
                                ),
                                0,
                                ink,
                            );
                        }
                    }
                }
            }
        }
        for (dir, side) in [(DIR_UP, -1), (DIR_DOWN, 1)] {
            if room.has_exit(dir) {
                self.square((x + size, y + side * size), (size / 7).max(1), [255, 204, 107]);
            }
        }
        Ok(())
    }

    fn label(&mut self, label: &super::MapLabel, min_x: i64, max_y: i64) {
        // Label positions refer to the top left in logical pixels. Keep the
        // unclipped origin when mapping visible pixel centres back to source.
        let cell = f64::from(self.cell) / 2.;
        // TMapPainter uses the same origin for a room centre and a label's top left.
        let left = ((f64::from(label.pos.0) - min_x as f64 + 2.) * cell).trunc() * 2. + cell;
        let top = ((max_y as f64 - f64::from(label.pos.1) + 2.) * cell).trunc() * 2. + cell;
        let Some(header) = label.pix.get(16..24) else {
            return;
        };
        let w = u32::from_be_bytes(header[..4].try_into().unwrap());
        let h = u32::from_be_bytes(header[4..].try_into().unwrap());
        if w == 0 || h == 0 || w > 4096 || h > 4096 || w * h > 4_194_304 {
            return;
        }
        let (width, height) = if label.no_scaling {
            (f64::from(w) * 2., f64::from(h) * 2.)
        } else {
            ((label.size.0 * cell).round() * 2., (label.size.1 * cell).round() * 2.)
        };
        if ![left, top, width, height].iter().all(|n| n.is_finite()) || width <= 0. || height <= 0. {
            return;
        }
        let x0 = (left as i32).max(0);
        let y0 = (top as i32).max(0);
        let x1 = ((left + width) as i32).min(self.width);
        let y1 = ((top + height) as i32).min(self.height);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        // Reserve room and exit work independently, even for labels below rooms.
        let pixels = (w * h) as usize * 2 + ((x1 - x0) * (y1 - y0)) as usize;
        let Some(leftover) = self
            .label_budget
            .checked_sub(label.pix.len())
            .and_then(|n| n.checked_sub(pixels))
        else {
            self.skipped_labels += 1;
            return;
        };
        self.label_budget = leftover;
        let Some(image) = super::label_image::read_png(&label.pix) else {
            return;
        };
        let channels = image.color.samples();
        let sample = |position: i32, start: f64, span: f64, n: usize| {
            (((f64::from(position) + 0.5 - start) / span * n as f64) as usize).min(n - 1)
        };
        for y in y0..y1 {
            let sy = sample(y, top, height, image.height);
            for x in x0..x1 {
                let sx = sample(x, left, width, image.width);
                let src = (sy * image.width + sx) * channels;
                let (rgb, alpha) = match image.data[src..src + channels] {
                    [v] => ([v; 3], 255),
                    [v, a] => ([v; 3], a),
                    [r, g, b] => ([r, g, b], 255),
                    [r, g, b, a] => ([r, g, b], a),
                    _ => unreachable!(),
                };
                let at = ((y * self.width + x) * 3) as usize;
                let a = u32::from(alpha);
                for (dest, value) in self.data[at..at + 3].iter_mut().zip(rgb) {
                    *dest = ((u32::from(value) * a + u32::from(*dest) * (255 - a) + 127) / 255) as u8;
                }
            }
        }
    }

    fn write(&self, file: &mut NamedTempFile) -> io::Result<()> {
        let mut encoder = png::Encoder::new(file, self.width as u32, self.height as u32);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        let mut writer = encoder.write_header().map_err(Error::other)?;
        writer.write_image_data(&self.data).map_err(Error::other)?;
        writer.finish().map_err(Error::other)
    }
}

// TMap::exportTargetProblem: a template is never written itself. Validate
// each derived path separately and retain the refusal of links and devices.
fn check_target(path: &Path, template: bool) -> io::Result<()> {
    let trailing = path
        .as_os_str()
        .as_encoded_bytes()
        .last()
        .is_some_and(|&c| std::path::is_separator(c as char));
    if (!template || trailing) && path.is_dir() {
        return Err(Error::other(format!("{} is a directory", path.display())));
    }
    let parent = if trailing {
        path.components().as_path()
    } else {
        path.parent().ok_or_else(|| Error::other("No export directory"))?
    };
    match parent.metadata() {
        Ok(meta) if !meta.is_dir() => return Err(Error::other(format!("{} is not a directory", parent.display()))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return Err(Error::other(format!("Directory {} does not exist", parent.display())))
        }
        Err(e) => return Err(e),
        _ => {}
    }
    if trailing {
        return Err(Error::other("No file name given"));
    }
    if !template {
        match path.symlink_metadata() {
            Ok(meta) if !meta.is_file() || meta.permissions().readonly() => {
                return Err(Error::other(format!("File {} is not writable", path.display())))
            }
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    Ok(())
}

impl Map {
    /// None requests all floors. Preflight and stage every image before publishing any.
    /// Returns how many image labels the rendering budget left out, counted once per floor image.
    pub fn export_area_image(&self, id: i32, path: &Path, level: Option<i32>) -> io::Result<usize> {
        let area = self
            .rooms
            .area(id)
            .ok_or_else(|| Error::other(format!("Area {id} not found")))?;
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .ok_or_else(|| Error::other("No file name given"))?;
        let path = std::path::absolute(path)?;
        check_target(&path, level.is_none())?;
        let extension = path.extension().and_then(|s| s.to_str()).unwrap_or("png");
        if !extension.eq_ignore_ascii_case("png") {
            return Err(Error::other(format!("Image format \"{extension}\" is not supported")));
        }
        let parent = path.parent().ok_or_else(|| Error::other("No export directory"))?;
        let mut floors = BTreeMap::<i32, Vec<&Room>>::new();
        let (mut min_x, mut max_x, mut min_y, mut max_y) = (i64::MAX, i64::MIN, i64::MAX, i64::MIN);
        for room in area
            .rooms()
            .iter()
            .filter_map(|&id| self.rooms.room(id))
            .filter(|room| !room.hidden && room.area() == id)
        {
            let (x, y) = (i64::from(room.x()), i64::from(room.y()));
            min_x = min_x.min(x);
            max_x = max_x.max(x);
            min_y = min_y.min(y);
            max_y = max_y.max(y);
            if level.is_none_or(|z| room.z() == z) {
                floors.entry(room.z()).or_default().push(room);
            }
        }
        if floors.is_empty() {
            return Err(Error::other(format!(
                "Area {id} has no visible rooms on the requested levels"
            )));
        }
        let (columns, rows) = (max_x - min_x + 1, max_y - min_y + 1);
        let cell = (1024 / columns.max(rows)).clamp(8, 50) * 2;
        let (width, height) = ((columns + 4) * cell, (rows + 4) * cell);
        if width > 8192
            || height > 8192
            || floors.len() > 128
            || width * height > 16_777_216
            || width * height * floors.len() as i64 > 33_554_432
        {
            return Err(Error::other("Area export exceeds image size or level limit"));
        }
        let position = |room: &Room| -> Point {
            let x = i64::from(room.x()) - min_x;
            let y = max_y - i64::from(room.y());
            (((x + 2) * cell + cell / 2) as i32, ((y + 2) * cell + cell / 2) as i32)
        };
        let mut staged = Vec::new();
        let mut canvas = Canvas {
            width: width as i32,
            height: height as i32,
            cell: cell as i32,
            data: vec![0; (width * height * 3) as usize],
            budget: 100_000_000,
            label_budget: 100_000_000,
            skipped_labels: 0,
        };
        for (z, rooms) in floors {
            let target = if level.is_some() {
                path.clone()
            } else {
                parent.join(format!("{stem}_level_{z}.{extension}"))
            };
            if level.is_none() {
                check_target(&target, false).map_err(|e| Error::other(format!("Failed to export Z level {z}: {e}")))?;
            }
            canvas.data.as_chunks_mut::<3>().0.fill(BG);
            let labels = |top| {
                area.labels.values().filter(move |label| {
                    !label.pix.is_empty() && label.show_on_top == top && f64::from(label.pos.2) == f64::from(z)
                })
            };
            for label in labels(false) {
                canvas.label(label, min_x, max_y);
            }
            for room in &rooms {
                let (x, y) = position(room);
                for dir in DIR_NORTH..=DIR_OUT {
                    let color = if room.has_exit_lock(dir) { LOCK } else { LINK };
                    if let Some(to) = self
                        .rooms
                        .room(room.exit(dir))
                        .filter(|r| !r.hidden && r.area() == id && r.z() == z && area.rooms().contains(&r.id()))
                    {
                        canvas.line((x, y), position(to), color)?;
                    } else if room.has_exit_stub(dir) || room.has_exit(dir) {
                        if let Some((dx, dy, 0)) = unit_vector(dir) {
                            let span = canvas.cell / 2;
                            canvas.line((x, y), (x + dx * span, y + dy * span), color)?;
                        }
                    }
                }
            }
            for room in rooms {
                canvas.room(self, room, position(room))?;
            }
            for label in labels(true) {
                canvas.label(label, min_x, max_y);
            }
            let mut file = NamedTempFile::new_in(parent).map_err(|e| {
                if e.kind() == io::ErrorKind::PermissionDenied {
                    Error::other(format!("Directory {} is not writable", parent.display()))
                } else {
                    e
                }
            })?;
            canvas.write(&mut file)?;
            staged.push((file, target));
        }
        for (file, target) in staged {
            file.persist(target).map_err(|e| e.error)?;
        }
        Ok(canvas.skipped_labels)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{map::DIR_EAST, Color};

    fn harbor() -> (Map, i32) {
        let mut map = Map::new();
        let area = map.rooms.add_area_named("Harbor");
        for id in 1..=3 {
            map.rooms.add_room(id);
            map.rooms.set_room_area(id, area);
        }
        map.rooms.set_room_coordinates(2, 1, 0, 0);
        map.rooms.set_room_coordinates(3, 0, 1, -1);
        map.rooms.set_exit(1, 2, DIR_EAST);
        map.rooms.room_mut(1).unwrap().environment = 301;
        map.custom_env_colors.insert(301, Color::rgb(5, 66, 17));
        (map, area)
    }

    fn magenta_png() -> Vec<u8> {
        let mut pix = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut pix, 1, 1);
            encoder.set_color(png::ColorType::Rgb);
            encoder
                .write_header()
                .unwrap()
                .write_image_data(&[255, 0, 255])
                .unwrap();
        }
        pix
    }

    #[test]
    fn skipped_label_leaves_budget_for_a_smaller_valid_image() {
        let mut label = crate::map::MapLabel {
            pos: (0., 0., 0.),
            size: (1., 1.),
            pix: magenta_png(),
            ..Default::default()
        };
        let mut canvas = Canvas {
            width: 40,
            height: 40,
            cell: 10,
            data: vec![0; 40 * 40 * 3],
            budget: 111,
            label_budget: label.pix.len() + 2 + 4,
            skipped_labels: 0,
        };
        canvas.label(&label, 0, 0);
        assert_eq!(canvas.skipped_labels, 1);
        assert!(canvas.data.iter().all(|&v| v == 0));
        label.size = (0.2, 0.2);
        canvas.label(&label, 0, 0);
        assert_eq!(canvas.data.as_chunks::<3>().0[25 * 40 + 25], [255, 0, 255]);
        assert_eq!(canvas.skipped_labels, 1);
        assert_eq!(canvas.label_budget, 0);
        assert_eq!(canvas.budget, 111);
    }

    #[test]
    fn image_label_starts_at_the_center_of_the_room_at_its_coordinates() {
        let (mut map, area) = harbor();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("origin.png");
        let pix = magenta_png();
        map.rooms.area_mut(area).unwrap().labels.insert(
            1,
            crate::map::MapLabel {
                pos: (0., 0., 0.), // room 1
                size: (0.1, 0.1),
                pix,
                show_on_top: true,
                ..Default::default()
            },
        );
        map.export_area_image(area, &path, Some(0)).unwrap();
        let mut reader = png::Decoder::new(std::io::Cursor::new(std::fs::read(path).unwrap()))
            .read_info()
            .unwrap();
        let mut data = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut data).unwrap();
        let pixel = |x: usize, y: usize| data.as_chunks::<3>().0[600 * y + x];
        assert_eq!(pixel(250, 350), [255, 0, 255]);
        assert_ne!(pixel(249, 350), [255, 0, 255]);
        assert_ne!(pixel(250, 349), [255, 0, 255]);
    }

    #[test]
    fn exhausting_label_work_still_publishes_rooms() {
        let (mut map, area) = harbor();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("crowded.png");
        // Truncated images exercise the same pre-decode charge without
        // making the test actually inflate fifty million pixels.
        let mut pix = vec![0; 16];
        pix.extend_from_slice(&2048_u32.to_be_bytes());
        pix.extend_from_slice(&2048_u32.to_be_bytes());
        for id in 0..14 {
            map.rooms.area_mut(area).unwrap().labels.insert(
                id,
                crate::map::MapLabel {
                    pos: (-5., 5., 0.),
                    size: (10., 10.),
                    pix: pix.clone(),
                    ..Default::default()
                },
            );
        }
        let skipped = map.export_area_image(area, &path, Some(0)).unwrap();
        assert!((1..14).contains(&skipped), "{skipped} of 14 labels skipped");
        let mut reader = png::Decoder::new(std::io::Cursor::new(std::fs::read(path).unwrap()))
            .read_info()
            .unwrap();
        let mut data = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut data).unwrap();
        assert_eq!(data.as_chunks::<3>().0[600 * 350 + 230], [5, 66, 17]);
    }

    #[test]
    fn huge_image_labels_clip_to_the_export_and_respect_room_layers() {
        let (mut map, area) = harbor();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("labels.png");
        let mut pix = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut pix, 2, 1);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            encoder
                .write_header()
                .unwrap()
                .write_image_data(&[0, 0, 0, 0, 255, 0, 255, 255])
                .unwrap();
        }
        for top in [false, true] {
            let label = crate::map::MapLabel {
                pos: (-10000., 10000., 0.),
                size: (20000., 20000.),
                pix: pix.clone(),
                show_on_top: top,
                ..Default::default()
            };
            map.rooms.area_mut(area).unwrap().labels.insert(1, label);
            map.export_area_image(area, &path, Some(0)).unwrap();
            let mut reader = png::Decoder::new(std::io::Cursor::new(std::fs::read(&path).unwrap()))
                .read_info()
                .unwrap();
            let mut data = vec![0; reader.output_buffer_size().unwrap()];
            let frame = reader.next_frame(&mut data).unwrap();
            assert_eq!((frame.width, frame.height), (600, 600));
            let pixel = |x: usize, y: usize| data.as_chunks::<3>().0[600 * y + x];
            assert_eq!(pixel(10, 10), BG);
            assert_eq!(pixel(252, 10), [255, 0, 255]);
            assert_eq!(pixel(270, 350), if top { [255, 0, 255] } else { [5, 66, 17] });
            map.export_area_image(area, &path, Some(-1)).unwrap();
            let mut reader = png::Decoder::new(std::io::Cursor::new(std::fs::read(&path).unwrap()))
                .read_info()
                .unwrap();
            reader.next_frame(&mut data).unwrap();
            assert_eq!(data.as_chunks::<3>().0[6252], BG);
        }
    }

    #[test]
    fn levels_align_and_preserve_colors_and_connections() {
        let (map, area) = harbor();
        let dir = tempfile::tempdir().unwrap();
        map.export_area_image(area, &dir.path().join("harbor.png"), None)
            .unwrap();
        for z in [-1, 0] {
            let path = dir.path().join(format!("harbor_level_{z}.png"));
            let bytes = std::fs::read(path).unwrap();
            let mut reader = png::Decoder::new(std::io::Cursor::new(bytes)).read_info().unwrap();
            let mut data = vec![0; reader.output_buffer_size().unwrap()];
            let frame = reader.next_frame(&mut data).unwrap();
            assert_eq!((frame.width, frame.height), (600, 600));
            let pixel = |x: usize, y: usize| data.as_chunks::<3>().0[600 * y + x];
            if z == 0 {
                assert_eq!(pixel(230, 350), [5, 66, 17]);
                assert_eq!(pixel(300, 350), LINK);
                assert_eq!(pixel(250, 250), BG);
            } else {
                assert_eq!(pixel(230, 350), BG);
                assert_eq!(pixel(300, 350), BG);
                assert_ne!(pixel(230, 250), BG);
            }
        }
    }

    #[test]
    fn export_reports_invalid_destinations_before_publishing() {
        let (map, area) = harbor();
        let dir = tempfile::tempdir().unwrap();
        let problem = |path: &Path, level| map.export_area_image(area, path, level).unwrap_err().to_string();
        let missing = dir.path().join("missing");
        assert_eq!(
            problem(&missing.join("a.png"), Some(0)),
            format!("Directory {} does not exist", missing.display())
        );
        assert!(problem(&dir.path().join("bad.format"), Some(0)).contains("format \"format\""));
        let occupied = dir.path().join("a_level_0.png");
        std::fs::create_dir(&occupied).unwrap();
        assert!(problem(&dir.path().join("a.png"), None).starts_with("Failed to export Z level 0: "));
        assert!(!dir.path().join("a_level_-1.png").exists());
    }

    #[test]
    fn failures_preserve_existing_output_and_clean_up_staged_images() {
        let (mut map, area) = harbor();
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("harbor_level_-1.png");
        std::fs::write(&first, "previous").unwrap();
        std::fs::create_dir(dir.path().join("harbor_level_0.png")).unwrap();
        assert!(map.export_area_image(area, &dir.path().join("harbor"), None).is_err());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
        map.rooms.set_room_coordinates(2, i32::MAX, 0, 0);
        assert!(map.export_area_image(area, &first, Some(0)).is_err());
        assert_eq!(std::fs::read_to_string(first).unwrap(), "previous");
    }
}
