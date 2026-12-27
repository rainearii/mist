//! Only images in the current frame can be requested. Never accept a file path
//! from the browser. IDs survive redraws but change when pixels are replaced.
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc, Mutex, OnceLock,
};

/// The most one frame may hold.
const COUNT: usize = 16;
const BYTES: usize = 8 * 1024 * 1024;

struct Image {
    id: u64,
    bytes: Vec<u8>,
    valid: OnceLock<bool>,
}

#[derive(Clone, Default)]
pub struct Images(Arc<Mutex<Vec<Arc<Image>>>>);

pub struct Frame<'a> {
    images: &'a Images,
    visible: Vec<Arc<Image>>,
    remaining: usize,
}

impl Images {
    pub fn frame(&self) -> Frame<'_> {
        Frame {
            images: self,
            visible: vec![],
            remaining: BYTES,
        }
    }

    /// Decode lazily on the blocking pool. Only a validated PNG goes to the webview.
    pub fn read(&self, id: u64) -> Option<Vec<u8>> {
        let image = self.0.lock().unwrap().iter().find(|i| i.id == id)?.clone();
        let valid = image.valid.get_or_init(|| mud_core::map::valid_label_png(&image.bytes));
        valid.then(|| image.bytes.clone())
    }
}

impl Frame<'_> {
    /// Add an image only while half the frame stays free for the maps after this one.
    pub fn add_spare(&mut self, bytes: &[u8]) -> Option<String> {
        let half = self.visible.len() < COUNT / 2 && self.remaining.saturating_sub(bytes.len()) >= BYTES / 2;
        (half || self.visible.iter().any(|i| i.bytes == bytes))
            .then(|| self.add(bytes))
            .flatten()
    }

    pub fn add(&mut self, bytes: &[u8]) -> Option<String> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        if bytes.is_empty() || bytes.len() > mud_core::map::MAX_LABEL_PNG_BYTES {
            return None;
        }
        if let Some(existing) = self.visible.iter().find(|i| i.bytes == bytes) {
            return Some(existing.id.to_string());
        }
        if self.visible.len() >= COUNT || bytes.len() > self.remaining {
            return None;
        }
        self.remaining -= bytes.len();
        let image = self
            .images
            .0
            .lock()
            .unwrap()
            .iter()
            .find(|i| i.bytes == bytes)
            .cloned()
            .unwrap_or_else(|| {
                Arc::new(Image {
                    id: NEXT.fetch_add(1, Ordering::Relaxed),
                    bytes: bytes.to_vec(),
                    valid: OnceLock::new(),
                })
            });
        let id = image.id.to_string();
        self.visible.push(image);
        Some(id)
    }
}

impl Drop for Frame<'_> {
    fn drop(&mut self) {
        *self.images.0.lock().unwrap() = std::mem::take(&mut self.visible);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn frame_reuses_ids_rejects_corrupt_data_and_forgets_removed_images() {
        let images = Images::default();
        let mut frame = images.frame();
        let id = frame.add(b"broken").unwrap();
        assert_eq!(frame.add(b"broken").unwrap(), id);
        drop(frame);
        assert!(images.read(id.parse().unwrap()).is_none());
        assert_eq!(images.frame().add(b"broken").unwrap(), id);
        let mut frame = images.frame();
        for i in 0..16 {
            // A map that comes early leaves half the frame to the later ones.
            assert_eq!(frame.add_spare(&[i]).is_some(), i < 8);
            assert!(frame.add(&[i]).is_some());
            assert!(frame.add_spare(&[i]).is_some());
        }
        assert!(frame.add(&[16]).is_none());
        drop(frame);
        assert_ne!(images.frame().add(b"broken").unwrap(), id);
    }
}
