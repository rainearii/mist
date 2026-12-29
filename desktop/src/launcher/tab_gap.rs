//! The place of the tab strip over a game page.
//!
//! A page that has the window to itself fills it, and leaves room for the strip below
//! its toolbar. It says where, and which parts of that room something of its own covers,
//! such as an open menu. Those parts are cut out of the strip, for the eye and the mouse.
//! Between games side by side the strip shows the dividers, and the games are what is cut out.
use tauri::Webview;

/// A report from a page, in screen pixels.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Gap {
    pub top: u32,
    /// Left, top, width and height within the strip.
    pub holes: Vec<Hole>,
}

pub type Hole = [i32; 4];

const PREFIX: &str = "about:blank#mist-Tabs-";
/// More than this never overlap in practice.
const MOST: usize = 8;
/// Larger than any strip. Its new size can still be on the way when the holes are cut.
const ALL: i32 = 32_000;

/// Reads what a page asks for: `<top>` and up to eight `-<left>.<top>.<width>.<height>`.
pub fn read(address: &str) -> Option<Gap> {
    let number = |text: &str| {
        let plain = (1..=5).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_digit());
        plain.then(|| text.parse::<u16>().ok()).flatten()
    };
    let mut parts = address.strip_prefix(PREFIX)?.split('-');
    let top = number(parts.next()?)?.into();
    let mut holes = Vec::new();
    for part in parts {
        if holes.len() == MOST {
            return None;
        }
        let sides = part.split('.').map(number).collect::<Option<Vec<_>>>()?;
        let sides: [u16; 4] = sides.try_into().ok()?;
        holes.push(sides.map(i32::from));
    }
    Some(Gap { top, holes })
}

/// Draws the strip after the games, without what `holes` returns at the time: GTK
/// draws in the order the pages came, whichever is on top.
#[cfg(target_os = "linux")]
pub fn prepare(strip: &Webview, holes: impl Fn() -> Vec<Hole> + Send + 'static) -> tauri::Result<()> {
    use gtk::{cairo, glib, prelude::*};
    use std::{cell::Cell, rc::Rc};
    strip.with_webview(move |view| {
        let strip = view.inner();
        let Some(parent) = strip
            .parent()
            .and_then(|parent| parent.downcast::<gtk::Container>().ok())
        else {
            return;
        };
        let last = Rc::new(Cell::new(false));
        let now = last.clone();
        strip.connect_draw(move |_, _| {
            if now.get() {
                glib::Propagation::Proceed
            } else {
                glib::Propagation::Stop
            }
        });
        let strip = strip.downgrade();
        parent.connect_local("draw", true, move |values| {
            let parent = values[0].get::<gtk::Container>().ok()?;
            let cr = values[1].get::<cairo::Context>().ok()?;
            let strip = strip.upgrade()?;
            if !strip.is_visible() {
                return Some(false.to_value());
            }
            let place = strip.allocation();
            let scale = f64::from(strip.scale_factor());
            let [left, top, width, height] = [place.x(), place.y(), place.width(), place.height()].map(f64::from);
            let _ = cr.save();
            cr.set_fill_rule(cairo::FillRule::EvenOdd);
            // Each clip keeps the strip without one hole.
            for hole in holes() {
                let [x, y, w, h] = hole.map(|side| f64::from(side) / scale);
                cr.rectangle(left, top, width, height);
                cr.rectangle(left + x, top + y, w, h);
                cr.clip();
            }
            last.set(true);
            parent.propagate_draw(&strip, &cr);
            last.set(false);
            let _ = cr.restore();
            Some(false.to_value())
        });
    })
}

/// Puts the strip above the games of its window, without the parts in `holes`.
#[cfg(target_os = "linux")]
pub fn raise(strip: &Webview, holes: Vec<Hole>) -> tauri::Result<()> {
    use gtk::{cairo, prelude::*};
    strip.with_webview(move |view| {
        let view = view.inner();
        let Some(window) = view.window() else { return };
        window.raise();
        let scale = view.scale_factor();
        let all = cairo::RectangleInt::new(0, 0, ALL, ALL);
        let left = cairo::Region::create_rectangle(&all);
        for hole in holes {
            let [x, y, w, h] = hole.map(|side| side / scale);
            let _ = left.subtract_rectangle(&cairo::RectangleInt::new(x, y, w, h));
        }
        window.input_shape_combine_region(&left, 0, 0);
        view.queue_draw();
    })
}

/// Puts the strip above the games of its window, without the parts in `holes`.
#[cfg(windows)]
pub fn raise(strip: &Webview, holes: Vec<Hole>) -> tauri::Result<()> {
    use windows::Win32::{
        Foundation::{HWND, RECT},
        Graphics::Gdi::{CombineRgn, CreateRectRgn, DeleteObject, GetWindowRgnBox, SetWindowRgn, RGN_DIFF, RGN_ERROR},
        UI::WindowsAndMessaging::{SetWindowPos, HWND_TOP, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE},
    };
    strip.with_webview(move |view| {
        let mut window = HWND::default();
        // SAFETY: this runs on the thread that owns the window. SetWindowRgn takes
        // over the region on success only, and every other region is deleted.
        unsafe {
            if view.controller().ParentWindow(&mut window).is_err() || window.is_invalid() {
                return;
            }
            let _ = SetWindowPos(
                window,
                Some(HWND_TOP),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
            let mut size = RECT::default();
            if holes.is_empty() {
                if GetWindowRgnBox(window, &mut size) != RGN_ERROR {
                    let _ = SetWindowRgn(window, None, true);
                }
                return;
            }
            let left = CreateRectRgn(0, 0, ALL, ALL);
            for [x, y, w, h] in holes {
                let hole = CreateRectRgn(x, y, x + w, y + h);
                let _ = CombineRgn(Some(left), Some(left), Some(hole), RGN_DIFF);
                let _ = DeleteObject(hole.into());
            }
            if SetWindowRgn(window, Some(left), true) == 0 {
                let _ = DeleteObject(left.into());
            }
        }
    })
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn raise(_: &Webview, _: Vec<Hole>) -> tauri::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_says_where_the_strip_goes_and_what_covers_it() {
        let gap = |top, holes: &[Hole]| {
            Some(Gap {
                top,
                holes: holes.to_vec(),
            })
        };
        assert_eq!(read("about:blank#mist-Tabs-57"), gap(57, &[]));
        assert_eq!(
            read("about:blank#mist-Tabs-0-4.0.200.36-300.10.5.26"),
            gap(0, &[[4, 0, 200, 36], [300, 10, 5, 26]])
        );
        let eight = format!("about:blank#mist-Tabs-1{}", "-1.2.3.4".repeat(8));
        assert_eq!(read(&eight).unwrap().holes.len(), 8);
        for wrong in [
            "about:blank#mist-Tabs-",
            "about:blank#mist-Tabs--1",
            "about:blank#mist-Tabs-+1",
            "about:blank#mist-Tabs-65536",
            "about:blank#mist-Tabs-000001",
            "about:blank#mist-Tabs-1-",
            "about:blank#mist-Tabs-1-1.2.3",
            "about:blank#mist-Tabs-1-1.2.3.4.5",
            "about:blank#mist-Tabs-1-1.2.3.x",
            "about:blank#mist-Pane",
            "https://example.com/#mist-Tabs-1",
            &(eight + "-1.2.3.4"),
        ] {
            assert_eq!(read(wrong), None, "{wrong}");
        }
    }
}
