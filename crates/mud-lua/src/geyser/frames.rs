//! Only server-owned consoles are writable via MXP. Script deletion can
//! free a name before the server closes its frame, so check ownership on
//! every write, including the end of a split destination.
use super::{Widget, Widgets, Windows};
use mud_core::mxp::frames::{Frame, Request, MAX_FRAMES};
use mud_core::{Console, LinkStore};
use std::collections::HashMap;

struct Host<'a> {
    widgets: &'a mut Widgets,
    consoles: &'a mut HashMap<String, Console>,
    labels: &'a HashMap<String, crate::console::LabelAppearance>,
    wide: bool,
}

impl Host<'_> {
    fn owns(&self, name: &str) -> bool {
        self.widgets.items.get(name).is_some_and(|w| w.frame)
    }

    fn open(&mut self, mut frame: Frame) -> bool {
        let name = frame.name.clone();
        if self.widgets.frames.iter().any(|f| f.name == name) {
            return self.focus(&name);
        }
        if self.widgets.frames.len() >= MAX_FRAMES
            || name.eq_ignore_ascii_case("main")
            || self.labels.contains_key(&name)
            || self.consoles.contains_key(&name)
            || self.widgets.items.contains_key(&name)
            || self.widgets.command_lines.contains_key(&name)
        {
            return false;
        }
        // A tab can only attach to an existing, server-owned host. Links
        // therefore point backwards in creation order and cannot cycle.
        frame.dock = frame.dock.filter(|name| frame.align == "client" && self.owns(name));
        frame.parent = frame.parent.filter(|name| self.owns(name));
        let mut visible = true;
        if let Some(dock) = &frame.dock {
            frame.parent = None;
            visible = !self.widgets.frames.iter().any(|f| f.dock.as_ref() == Some(dock));
            if let Some(parent) = self.widgets.items.get_mut(dock) {
                parent.visible = false;
            }
        }
        let mut console = Console::new();
        console.buffer.wide_ambiguous = self.wide;
        console.buffer.set_buffer_size(1000, 100);
        console.scrolling_enabled = frame.scrolling;
        self.consoles.insert(name.clone(), console);
        self.widgets.stack_serial += 1;
        self.widgets.items.insert(
            name,
            Widget {
                kind: "miniconsole",
                frame: true,
                visible,
                tooltip: frame.title.clone(),
                title: frame.title.clone(),
                fill: [0, 0, 0, 255],
                parent: "main".into(),
                size: (160, 120),
                stack_order: self.widgets.stack_serial,
                ..Widget::default()
            },
        );
        self.widgets.frames.push(frame);
        true
    }

    fn focus(&mut self, name: &str) -> bool {
        if !self.owns(name) {
            return false;
        }
        if let Some(dock) = self
            .widgets
            .frames
            .iter()
            .find(|f| f.name == name)
            .and_then(|f| f.dock.as_ref())
        {
            for tab in self.widgets.frames.iter().filter(|f| f.dock.as_ref() == Some(dock)) {
                if let Some(w) = self.widgets.items.get_mut(&tab.name).filter(|w| w.frame) {
                    w.visible = tab.name == name;
                }
            }
        }
        if let Some(widget) = self.widgets.items.get_mut(name).filter(|w| w.frame) {
            widget.visible = true;
            true
        } else {
            false
        }
    }

    fn close(&mut self, name: &str) {
        let Some(i) = self.widgets.frames.iter().position(|f| f.name == name) else {
            return;
        };
        let removed = self.widgets.frames.remove(i);
        let mut was_visible = false;
        if self.owns(name) {
            was_visible = self.widgets.items.remove(name).is_some_and(|item| item.visible);
            self.consoles.remove(name);
        }
        while let Some(child) = self
            .widgets
            .frames
            .iter()
            .find(|f| f.parent.as_deref() == Some(name) || f.dock.as_deref() == Some(name))
            .map(|f| f.name.clone())
        {
            self.close(&child);
        }
        if let Some(dock) = removed.dock.filter(|_| was_visible) {
            let next = self
                .widgets
                .frames
                .iter()
                .find(|f| f.dock.as_ref() == Some(&dock) && self.owns(&f.name))
                .map_or(dock, |f| f.name.clone());
            self.focus(&next);
        }
    }

    fn request(&mut self, request: Request) -> bool {
        match request {
            Request::Open(frame) => self.open(frame),
            Request::Focus(name) => self.focus(&name),
            Request::Close(name) => {
                self.close(&name);
                true
            }
            Request::Destination { name, eof, eol } if self.owns(&name) => {
                let Some(console) = self.consoles.get_mut(&name) else {
                    return false;
                };
                if eof {
                    console.clear();
                } else if eol {
                    console.buffer.clear_last_line();
                }
                true
            }
            Request::Line { name, text, cells } if self.owns(&name) => {
                let Some(console) = self.consoles.get_mut(&name) else {
                    return false;
                };
                let b = &mut console.buffer;
                b.append_formatted(&text, &cells, &LinkStore::default());
                let mut remaining = 65_536usize;
                for i in (0..b.lines.len()).rev() {
                    let Some(left) = remaining.checked_sub(b.lines[i].len()) else {
                        b.delete_lines(0, i as i32);
                        break;
                    };
                    remaining = left;
                }
                console.follow_new_lines();
                true
            }
            _ => false,
        }
    }
}

// Frame geometry is computed in creation order, starting inside the
// profile's own borders. Nested panels and tabs never reserve main space.
#[derive(Clone, Copy)]
struct Rect {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

fn pixels(spec: &str, span: i32, cell: i32) -> i32 {
    let value = spec.trim().to_ascii_lowercase();
    let (number, factor) = if let Some(p) = value.strip_suffix('%') {
        (p, span as f64 / 100.0)
    } else if let Some(c) = value.strip_suffix('c') {
        (c, cell as f64)
    } else {
        (value.trim_end_matches("px"), 1.0)
    };
    (number.parse::<f64>().unwrap_or_default() * factor) as i32
}

impl Rect {
    fn place(&mut self, f: &Frame, (cw, ch): (i32, i32)) -> Self {
        let mut w = pixels(&f.width, self.w, cw).clamp(0, 4096);
        let mut h = pixels(&f.height, self.h, ch).clamp(0, 4096);
        if w < 50 {
            w = 100;
        }
        if f.width.to_ascii_lowercase().ends_with('c') {
            w += 4;
        }
        if f.height.to_ascii_lowercase().ends_with('c') {
            h = h.max(if f.header { 54 } else { 30 }) + 4 + if f.header { 30 } else { 0 };
        } else if h < 20 {
            h = 50;
        }
        w = w.min(self.w).min(4096);
        h = h.min(self.h).min(4096);
        let (mut x, mut y) = (self.x, self.y);
        if f.external || f.left.is_some() || f.top.is_some() {
            x += pixels(f.left.as_deref().unwrap_or("0"), self.w, cw).clamp(0, self.w - w);
            y += pixels(f.top.as_deref().unwrap_or("0"), self.h, ch).clamp(0, self.h - h);
        } else if matches!(f.align.as_str(), "top" | "bottom") {
            w = self.w.min(4096);
            if f.align == "bottom" {
                y += self.h - h;
            } else {
                self.y += h;
            }
            self.h -= h;
        } else {
            h = self.h.min(4096);
            if f.align == "right" {
                x += self.w - w;
            } else {
                self.x += w;
            }
            self.w -= w;
        }
        Self { x, y, w, h }
    }
}

impl Windows {
    pub fn frame_borders(&self) -> [i32; 4] {
        std::array::from_fn(|i| self.borders[i].saturating_add(self.widgets.frame_edges[i]))
    }

    pub(crate) fn frame_grid(&self) -> (i32, i32) {
        let (cols, rows) = self.main_grid.unwrap_or((80, 24));
        let (cw, ch) = crate::console::font_metrics(self.main_text_font().1);
        let [t, r, b, l] = self.widgets.frame_edges;
        ((cols - (l + r) / cw).max(0), (rows - (t + b) / ch).max(0))
    }

    pub(crate) fn layout_frames(&mut self) {
        self.widgets.frame_edges = [0; 4];
        if self.widgets.frames.is_empty() {
            return;
        }
        let scale = crate::console::font_metrics(self.main_text_font().1);
        let (cols, rows) = self.main_grid.unwrap_or((80, 24));
        let (width, height) = self
            .main_window_size
            .unwrap_or((cols.saturating_mul(scale.0), rows.saturating_mul(scale.1)));
        let [t, r, b, l] = self.borders.map(|v| v.clamp(0, 65535));
        let mut area = Rect {
            x: l,
            y: t,
            w: (width.clamp(0, 65535) - l - r).max(0),
            h: (height.clamp(0, 65535) - t - b).max(0),
        };
        let full = area;
        let mut boxes = HashMap::<&str, Rect>::new();
        let mut available = HashMap::<&str, Rect>::new();
        for f in &self.widgets.frames {
            let Some(widget) = self.widgets.items.get_mut(&f.name).filter(|w| w.frame) else {
                continue;
            };
            let mut rect = if let Some(tab) = f.dock.as_deref().and_then(|n| boxes.get(n)) {
                *tab
            } else if let Some(parent) = f.parent.as_deref().and_then(|n| available.get_mut(n)) {
                parent.place(f, scale)
            } else {
                area.place(f, scale)
            };
            if widget.parent == "main" {
                if !widget.frame_moved {
                    widget.position = (rect.x, rect.y);
                }
                if !widget.frame_resized {
                    widget.size = (rect.w, rect.h);
                } else if f.external {
                    rect.w = widget.size.0.clamp(0, 4096);
                    rect.h = widget.size.1.clamp(0, 4096);
                }
            }
            boxes.insert(&f.name, rect);
            available.insert(&f.name, rect);
        }
        self.widgets.frame_edges = [
            area.y - t,
            full.w - area.w - (area.x - l),
            full.h - area.h - (area.y - t),
            area.x - l,
        ];
    }
}

impl Windows {
    pub fn decode_mxp_frames(
        &mut self,
        data: &[u8],
        prompt: bool,
        processor: &mut mud_core::mxp::Mxp,
    ) -> Vec<(mud_core::Line, bool)> {
        let mut host = Host {
            widgets: &mut self.widgets,
            consoles: &mut self.consoles,
            labels: &self.labels,
            wide: self.main.buffer.wide_ambiguous,
        };
        let mut layout = false;
        let rows = self
            .main
            .buffer
            .decode_mxp_frames(data, prompt, processor, &mut |request| {
                layout |= matches!(request, Request::Open(_) | Request::Close(_));
                host.request(request)
            });
        if layout {
            self.layout_frames();
        }
        rows
    }

    pub fn clear_mxp_frames(&mut self) {
        self.widgets.frame_edges = [0; 4];
        for frame in self.widgets.frames.drain(..) {
            if self.widgets.items.get(&frame.name).is_some_and(|w| w.frame) {
                self.widgets.items.remove(&frame.name);
                self.consoles.remove(&frame.name);
            }
        }
    }
}
