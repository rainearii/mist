//! The offline spec window has no renderer to report dock rectangles.
//! Follow automatic extents and the default split groups in ui/widgets.ts layoutPanels.
use mud_lua::console::Windows;

pub fn layout(w: &mut Windows) {
    const TITLE: i32 = 30;
    const STRIP: i32 = 32;
    let Some((width, height)) = w.main_window_size else {
        return;
    };
    // The renderer receives siblings in this order from widgets::visible_widgets.
    let mut docks: Vec<_> = w
        .widgets
        .items
        .iter_mut()
        .filter(|(_, item)| item.kind == "userwindow" && item.visible)
        .collect();
    docks.sort_unstable_by_key(|(name, item)| (item.stack_order, *name));
    let count = |side| docks.iter().filter(|(_, item)| item.dock == side).count() as i32;
    let groups = [count("left"), count("right"), count("top"), count("bottom")];
    let side = (width * 33 + 50).div_euclid(100).min(360);
    let end = (height * 30 + 50).div_euclid(100).min(260);
    let top = if groups[2] > 0 { end } else { 0 };
    let bottom = if groups[3] > 0 { end } else { 0 };
    let span = height - top - bottom;
    let mut next = [0; 4];
    for (name, item) in docks {
        let (edge, x, y, dx, dy) = match item.dock {
            "left" => (0, 0, top, side, span),
            "right" => (1, width - side, top, side, span),
            "top" => (2, 0, 0, width, top),
            "bottom" => (3, 0, height - bottom, width, bottom),
            _ => continue,
        };
        let slots = groups[edge];
        let slot = next[edge];
        next[edge] += 1;
        let offset = if slots > 1 { STRIP } else { 0 };
        let available = (dy - offset).max(0);
        let (x, y, width, height) = if edge < 2 {
            let cell = available / slots;
            (x, y + offset + cell * slot, dx, cell)
        } else {
            let cell = dx / slots;
            (x + cell * slot, y + offset, cell, available)
        };
        if width > 0 && height > TITLE {
            item.position = (x, y);
            item.size = (width, height - TITLE);
            w.user_window_sizes.insert(name.clone(), item.size);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_positions_follow_renderer_order_and_round_down() {
        let mut w = Windows::new();
        w.main_window_size = Some((801, 601));
        for (name, side, order) in [
            ("a", "right", 2),
            ("b", "right", 1),
            ("c", "bottom", 0),
            ("d", "bottom", 0),
        ] {
            let item = w.widgets.items.entry(name.into()).or_default();
            item.kind = "userwindow";
            item.dock = side;
            item.stack_order = order;
            item.visible = true;
        }
        layout(&mut w);
        let rect = |name: &str| {
            let item = &w.widgets.items[name];
            (item.position, item.size)
        };
        assert_eq!(rect("b"), ((537, 32), (264, 164)));
        assert_eq!(rect("a"), ((537, 226), (264, 164)));
        assert_eq!(rect("c"), ((0, 453), (400, 118)));
        assert_eq!(rect("d"), ((400, 453), (400, 118)));
    }
}
