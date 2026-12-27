//! TLuaInterpreterUI::movieFunc. Composite GIF subframes once so every
//! graphical frontend can seek without replaying prior disposal operations.
use super::*;
use gif::{DisposalMethod, Repeat};
use std::{io::Read, sync::Arc};

#[derive(serde::Serialize)]
pub struct Movie {
    pub id: u64,
    pub width: usize,
    pub height: usize,
    delays: Vec<u32>,
    repeats: Option<u16>,
    speed: i32,
    paused: bool,
    scaled: bool,
    frame: usize,
    seek: u64,
    starts: u64,
    #[serde(skip)]
    pub pixels: Arc<[u8]>,
}

impl Movie {
    pub(crate) fn is_playing(&self) -> bool {
        !self.paused
    }

    pub(crate) fn stop(&mut self) {
        self.paused = true;
        self.frame = 0;
        self.seek += 1;
    }

    fn decode(data: &[u8], limit: usize) -> Result<Self, &'static str> {
        let mut options = gif::DecodeOptions::new();
        options.set_color_output(gif::ColorOutput::RGBA);
        options.check_frame_consistency(true);
        let mut decoder = options.read_info(data).map_err(|_| "invalid GIF header")?;
        let (width, height) = (decoder.width() as usize, decoder.height() as usize);
        if !(1..=2048).contains(&width) || !(1..=2048).contains(&height) {
            return Err("invalid or excessive GIF dimensions");
        }
        let stride = width * height * 4;
        let mut canvas = vec![0; stride];
        let mut pixels = Vec::new();
        let mut delays = Vec::new();
        while let Some(frame) = decoder.read_next_frame().map_err(|_| "invalid GIF frame")? {
            if delays.len() >= 512 || pixels.len() + stride > limit {
                return Err("movie frame or memory limit exceeded");
            }
            let left = frame.left as usize;
            let top = frame.top as usize;
            let w = frame.width as usize;
            let h = frame.height as usize;
            if w == 0 || h == 0 || left + w > width || top + h > height || frame.buffer.len() != w * h * 4 {
                return Err("invalid GIF frame geometry");
            }
            let previous = (frame.dispose == DisposalMethod::Previous).then(|| canvas.clone());
            for (row, src) in frame.buffer.chunks_exact(w * 4).enumerate() {
                let start = ((top + row) * width + left) * 4;
                for (dest, pixel) in canvas[start..start + w * 4]
                    .as_chunks_mut::<4>()
                    .0
                    .iter_mut()
                    .zip(src.as_chunks::<4>().0)
                {
                    if pixel[3] != 0 {
                        dest.copy_from_slice(pixel);
                    }
                }
            }
            pixels.extend_from_slice(&canvas);
            delays.push(if frame.delay < 2 {
                100
            } else {
                u32::from(frame.delay) * 10
            });
            if let Some(old) = previous {
                canvas = old;
            } else if frame.dispose == DisposalMethod::Background {
                for row in top..top + h {
                    let start = (row * width + left) * 4;
                    canvas[start..start + w * 4].fill(0);
                }
            }
        }
        if delays.is_empty() {
            return Err("GIF has no frames");
        }
        let repeats = match decoder.repeat() {
            Repeat::Infinite => None,
            Repeat::Finite(n) => Some(n),
        };
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Ok(Self {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            width,
            height,
            delays,
            repeats,
            speed: 100,
            paused: false,
            scaled: false,
            frame: 0,
            seek: 0,
            starts: 0,
            pixels: pixels.into(),
        })
    }
}

pub(super) fn control(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let name = a.string(1, "label name")?;
    if name.is_empty() {
        return warn(lua, "label name cannot be an empty string");
    }
    if a.func() == "setMovie" {
        const LIMIT: u64 = 8 * 1024 * 1024;
        let path = a.string(2, "movie (gif) path")?;
        if !w.labels.contains_key(&name) {
            return warn(lua, format!("label '{name}' does not exist"));
        }
        let invalid = || {
            if path.len() <= 4096 && !path.contains("://") && !path.chars().any(char::is_control) {
                warn(lua, format!("no valid movie found at '{path}'"))
            } else {
                warn(lua, "no valid movie found")
            }
        };
        let Ok(metadata) = std::fs::metadata(&path) else {
            return invalid();
        };
        if !metadata.is_file() || metadata.len() > LIMIT {
            return warn(lua, "expected a local GIF up to 8 MiB");
        }
        let mut data = Vec::new();
        if std::fs::File::open(&path)
            .and_then(|f| f.take(LIMIT + 1).read_to_end(&mut data))
            .is_err()
            || data.len() as u64 > LIMIT
        {
            return warn(lua, "could not read GIF");
        }
        let used: usize = w
            .labels
            .iter()
            .filter(|(key, _)| **key != name)
            .filter_map(|(_, l)| l.movie.as_ref())
            .map(|m| m.pixels.len())
            .sum();
        match Movie::decode(
            &data,
            (64 * 1024 * 1024usize).saturating_sub(used).min(16 * 1024 * 1024),
        ) {
            Ok(movie) => {
                let label = w.labels.get_mut(&name).unwrap();
                label.movie = Some(movie);
                label.movie_registered = true;
                if let Some(item) = w.widgets.items.get_mut(&name) {
                    item.text.clear();
                    item.text_assigned = false;
                }
            }
            Err(msg @ ("movie frame or memory limit exceeded" | "invalid or excessive GIF dimensions")) => {
                return warn(lua, msg);
            }
            Err(_) => return invalid(),
        }
        return ret(lua, true);
    }
    let Some(label) = w.labels.get_mut(&name) else {
        return warn(lua, format!("label \"{name}\" not found"));
    };
    let Some(movie) = label.movie.as_mut() else {
        return warn(lua, format!("no movie found at label '{name}'"));
    };
    match a.func() {
        "startMovie" => {
            movie.paused = false;
            movie.starts += 1;
        }
        "pauseMovie" => movie.paused = true,
        "scaleMovie" => movie.scaled = a.len() < 2 || a.boolean(2, "activate/deactivate scaling movie")?,
        "setMovieSpeed" => {
            let speed = a.int(2, "movie playback speed in %")?;
            if !(0..=10000).contains(&speed) {
                return warn(lua, "movie speed outside 0 to 10000 percent");
            }
            movie.speed = speed;
        }
        "setMovieFrame" => {
            let frame = a.int(2, "movie frame number")? as usize;
            if frame >= movie.delays.len() {
                return ret(lua, false);
            }
            movie.frame = frame;
            movie.seek += 1;
        }
        _ => unreachable!(),
    }
    ret(lua, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn previous_and_background_disposal_restore_partial_frames() {
        let mut bytes = Vec::new();
        {
            let mut enc = gif::Encoder::new(&mut bytes, 2, 1, &[255, 0, 0, 0, 255, 0]).unwrap();
            for (left, index, dispose) in [
                (0, 0, DisposalMethod::Keep),
                (0, 1, DisposalMethod::Previous),
                (1, 1, DisposalMethod::Background),
                (0, 0, DisposalMethod::Keep),
            ] {
                enc.write_frame(&gif::Frame {
                    width: 1,
                    height: 1,
                    left,
                    dispose,
                    buffer: vec![index].into(),
                    ..Default::default()
                })
                .unwrap();
            }
        }
        let movie = Movie::decode(&bytes, 32).unwrap();
        assert_eq!(&movie.pixels[16..24], &[255, 0, 0, 255, 0, 255, 0, 255]);
        assert_eq!(&movie.pixels[24..], &[255, 0, 0, 255, 0, 0, 0, 0]);
        assert!(Movie::decode(&bytes, 31).is_err());
        assert!(Movie::decode(&bytes[..14], 32).is_err());
    }
}
