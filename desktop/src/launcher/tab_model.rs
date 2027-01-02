//! Which game tabs each desktop window holds, in what order, and which is active.
//! It knows nothing of real windows: `tabs.rs` keeps those in step with it.
//!
//! A tab ID is in one window only. A window without tabs is dropped, and one with
//! tabs always has an active tab, which is never marked unread.
//!
//! Some tabs of a window can form a split. They show side by side while one of them
//! is active. Any other tab shows alone, and going back to the split shows it again.

use serde_json::{json, Value};

/// More games than this would leave none of them readable.
pub const SPLIT_LIMIT: usize = 4;

#[derive(Clone, Default)]
pub struct Model {
    groups: Vec<Group>,
}

#[derive(Clone)]
struct Group {
    id: String,
    active: String,
    tabs: Vec<Tab>,
    /// Empty, or at least two tab IDs in the order they show.
    split: Vec<String>,
}

#[derive(Clone)]
struct Tab {
    id: String,
    name: String,
    connected: bool,
    unread: bool,
    /// Updates with new text since the tab was last on screen.
    count: u32,
    alert: bool,
    unsaved: bool,
}

impl Tab {
    fn read(&mut self) {
        self.unread = false;
        self.count = 0;
        self.alert = false;
    }
}

impl Group {
    fn shown(&self) -> Vec<String> {
        if self.split.contains(&self.active) {
            self.split.clone()
        } else {
            vec![self.active.clone()]
        }
    }

    fn leave_split(&mut self, id: &str) {
        self.split.retain(|entry| entry != id);
        if self.split.len() < 2 {
            self.split.clear();
        }
    }

    // Nothing on screen stays marked unread.
    fn see(&mut self) {
        let shown = self.shown();
        for tab in self.tabs.iter_mut().filter(|t| shown.contains(&t.id)) {
            tab.read();
        }
    }
}

fn validate_id(id: &str) -> Result<(), String> {
    if id.is_empty() || id.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("Invalid tab or window ID".into());
    }
    Ok(())
}

impl Model {
    fn find_group(&self, group: &str) -> Option<&Group> {
        self.groups.iter().find(|g| g.id == group)
    }

    fn locate(&self, id: &str) -> Option<(usize, usize)> {
        self.groups
            .iter()
            .enumerate()
            .find_map(|(i, g)| g.tabs.iter().position(|t| t.id == id).map(|j| (i, j)))
    }

    fn position(&self, id: &str) -> Result<(usize, usize), String> {
        self.locate(id).ok_or_else(|| "Unknown tab".into())
    }

    pub fn add(&mut self, group: &str, id: &str, name: &str) -> Result<(), String> {
        validate_id(group)?;
        validate_id(id)?;
        if self.locate(id).is_some() {
            return Err("Duplicate tab ID".into());
        }
        self.insert(
            group,
            Tab {
                id: id.into(),
                name: name.into(),
                connected: true,
                unread: false,
                count: 0,
                alert: false,
                unsaved: false,
            },
            "",
        );
        Ok(())
    }

    // New arrivals become active. The caller has already checked the anchor.
    fn insert(&mut self, group: &str, mut tab: Tab, before: &str) {
        tab.read();
        if let Some(g) = self.groups.iter_mut().find(|g| g.id == group) {
            let index = g.tabs.iter().position(|t| t.id == before).unwrap_or(g.tabs.len());
            g.active = tab.id.clone();
            g.tabs.insert(index, tab);
        } else {
            self.groups.push(Group {
                id: group.into(),
                active: tab.id.clone(),
                tabs: vec![tab],
                split: Vec::new(),
            });
        }
    }

    fn take(&mut self, i: usize, j: usize) -> Tab {
        let g = &mut self.groups[i];
        let tab = g.tabs.remove(j);
        if g.tabs.is_empty() {
            self.groups.remove(i);
        } else {
            let place = g.split.iter().position(|id| *id == tab.id);
            if g.active == tab.id {
                // A split keeps showing its other tabs. Otherwise prefer the
                // tab to the right, falling back to the previous one.
                g.active = match place {
                    Some(at) => g.split[if at + 1 < g.split.len() { at + 1 } else { at - 1 }].clone(),
                    None => g.tabs[j.min(g.tabs.len() - 1)].id.clone(),
                };
            }
            g.leave_split(&tab.id);
            g.see();
        }
        tab
    }

    /// The right neighbour becomes active, else the left one. A window without tabs is forgotten.
    pub fn remove(&mut self, id: &str) -> Result<(), String> {
        let (i, j) = self.position(id)?;
        self.take(i, j);
        Ok(())
    }

    pub fn select(&mut self, id: &str) -> Result<(), String> {
        let (i, j) = self.position(id)?;
        let g = &mut self.groups[i];
        g.active = g.tabs[j].id.clone();
        g.see();
        Ok(())
    }

    /// Shows a tab next to another one of the same window and makes it active. A tab
    /// that already shows next to others brings those along.
    pub fn beside(&mut self, id: &str, other: &str) -> Result<(), String> {
        let (i, _) = self.position(id)?;
        if id == other || self.position(other)?.0 != i {
            return Err("Choose another tab of this window".into());
        }
        let g = &mut self.groups[i];
        let mut split = std::mem::take(&mut g.split);
        if !split.iter().any(|entry| entry == id || entry == other) {
            split.clear();
        }
        for entry in [other, id] {
            if !split.iter().any(|shown| shown == entry) {
                split.push(entry.into());
            }
        }
        if split.len() > SPLIT_LIMIT {
            split.pop();
            g.split = split;
            return Err(format!("At most {SPLIT_LIMIT} games fit side by side"));
        }
        g.split = split;
        g.active = id.into();
        g.see();
        Ok(())
    }

    /// Takes a tab out of the split and shows it alone.
    pub fn alone(&mut self, id: &str) -> Result<(), String> {
        let (i, _) = self.position(id)?;
        self.groups[i].leave_split(id);
        self.select(id)
    }

    /// The tabs on screen in a window, in the order they show.
    pub fn shown(&self, group: &str) -> Vec<String> {
        self.find_group(group).map(Group::shown).unwrap_or_default()
    }

    /// Moves a tab in front of `before`, or to the end when that is empty. A tab from another window becomes
    /// active there.
    pub fn move_to(&mut self, id: &str, group: &str, before: &str) -> Result<(), String> {
        validate_id(group)?;
        let (i, j) = self.position(id)?;
        if !before.is_empty() && self.group(before).as_deref() != Some(group) {
            return Err("Insertion target is outside the destination window".into());
        }
        if id == before {
            return Ok(());
        }
        if self.groups[i].id == group {
            // Reordering preserves selection and window order, even for a sole tab.
            let tabs = &mut self.groups[i].tabs;
            let tab = tabs.remove(j);
            let index = tabs.iter().position(|t| t.id == before).unwrap_or(tabs.len());
            tabs.insert(index, tab);
        } else {
            let tab = self.take(i, j);
            self.insert(group, tab, before);
        }
        Ok(())
    }

    pub fn group(&self, id: &str) -> Option<String> {
        self.locate(id).map(|(i, _)| self.groups[i].id.clone())
    }

    pub fn active(&self, group: &str) -> Option<String> {
        self.find_group(group).map(|g| g.active.clone())
    }

    pub fn groups(&self) -> Vec<String> {
        self.groups.iter().map(|g| g.id.clone()).collect()
    }

    pub fn ids(&self, group: &str) -> Vec<String> {
        self.find_group(group)
            .into_iter()
            .flat_map(|g| &g.tabs)
            .map(|t| t.id.clone())
            .collect()
    }

    /// Bits: 1 connected, 2 new text, 4 alert. The client sends bit 2 once for each update
    /// with new text, however many lines it has. A tab on screen never counts as unread.
    pub fn status(&mut self, id: &str, flags: u8) {
        let Some((i, j)) = self.locate(id) else {
            return;
        };
        let background = !self.groups[i].shown().iter().any(|entry| entry == id);
        let tab = &mut self.groups[i].tabs[j];
        tab.connected = flags & 1 != 0;
        if !background {
            tab.read();
            return;
        }
        if flags & 2 != 0 {
            tab.unread = true;
            tab.count = tab.count.saturating_add(1);
        }
        tab.alert = flags & 4 != 0;
    }

    pub fn set_unsaved(&mut self, id: &str, unsaved: bool) {
        if let Some((i, j)) = self.locate(id) {
            self.groups[i].tabs[j].unsaved = unsaved;
        }
    }

    pub fn unsaved(&self, id: &str) -> bool {
        self.locate(id).is_some_and(|(i, j)| self.groups[i].tabs[j].unsaved)
    }

    /// How many tabs have texts that are not saved.
    pub fn unsaved_count(&self) -> usize {
        self.groups.iter().flat_map(|g| &g.tabs).filter(|t| t.unsaved).count()
    }

    /// What the strip page draws. It holds IDs and names only.
    pub fn view(&self, group: &str) -> Value {
        let mut tabs = Vec::new();
        let mut windows = Vec::new();
        let mut active = "";
        let mut split = &Vec::new();
        for g in &self.groups {
            if g.id == group {
                active = &g.active;
                split = &g.split;
                tabs.extend(g.tabs.iter().map(|t| json!({"id": t.id, "name": t.name, "connected":t.connected, "unread":t.unread, "count":t.count, "alert":t.alert, "unsaved":t.unsaved})));
            } else if let Some(tab) = g.tabs.iter().find(|t| t.id == g.active) {
                windows.push(json!({"id": g.id, "name": tab.name}));
            }
        }
        json!({"active": active, "tabs": tabs, "windows": windows, "split": split})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout() -> Model {
        let mut model = Model::default();
        model.add("left", "a", "Alpha").unwrap();
        model.add("left", "b", "Beta").unwrap();
        model.add("left", "c", "Gamma").unwrap();
        model.add("right", "d", "Alpha").unwrap();
        model
    }

    #[test]
    fn activity_stays_with_background_tabs_until_selected() {
        let mut m = layout();
        m.status("a", 7);
        m.status("c", 7);
        let tabs = m.view("left")["tabs"].clone();
        assert_eq!(tabs[0]["unread"], true);
        assert_eq!(tabs[0]["alert"], true);
        assert_eq!(tabs[0]["count"], 1);
        assert_eq!(tabs[2]["unread"], false);
        assert_eq!(tabs[2]["count"], 0);
        assert_eq!(m.active("left").unwrap(), "c");
        // Only new text counts, not a lost connection or an alert.
        m.status("a", 3);
        m.status("a", 5);
        m.status("a", 0);
        assert_eq!(m.view("left")["tabs"][0]["count"], 2);
        assert_eq!(m.view("left")["tabs"][0]["connected"], false);
        assert_eq!(m.view("left")["tabs"][0]["unread"], true);
        m.move_to("a", "right", "").unwrap();
        assert_eq!(m.view("right")["tabs"][1]["unread"], false);
        assert_eq!(m.view("right")["tabs"][1]["count"], 0);
        m.status("d", 3);
        m.remove("a").unwrap();
        assert_eq!(m.view("right")["tabs"][0]["unread"], false);
    }

    #[test]
    fn unsaved_texts_stay_with_their_tab() {
        let mut m = layout();
        m.set_unsaved("a", true);
        m.status("a", 1);
        m.move_to("a", "right", "").unwrap();
        assert_eq!(m.view("right")["tabs"][1]["unsaved"], true);
        assert_eq!(m.unsaved_count(), 1);
        assert!(m.unsaved("a") && !m.unsaved("b") && !m.unsaved("gone"));
        m.set_unsaved("a", false);
        assert!(!m.unsaved("a"));
    }

    #[test]
    fn views_follow_selection() {
        let mut m = layout();
        assert_eq!(
            m.view("right"),
            json!({
                "active":"d", "tabs":[{"id":"d","name":"Alpha","connected":true,"unread":false,"count":0,"alert":false,"unsaved":false}],
                "windows":[{"id":"left","name":"Gamma"}], "split":[]
            })
        );
        m.select("b").unwrap();
        assert_eq!(m.view("right")["windows"][0]["name"], "Beta");
        assert_eq!(m.view("left")["active"], "b");
    }

    #[test]
    fn closing_selects_right_then_left_and_drops_empty_windows() {
        let mut m = layout();
        m.select("b").unwrap();
        m.remove("b").unwrap();
        assert_eq!(m.active("left").as_deref(), Some("c"));
        m.remove("c").unwrap();
        assert_eq!(m.active("left").as_deref(), Some("a"));
        m.remove("a").unwrap();
        assert_eq!(m.groups(), ["right"]);
        assert_eq!(m.group("a"), None);
        assert_eq!(m.active("left"), None);
        assert!(m.ids("left").is_empty());
        m.remove("d").unwrap();
        assert_eq!(m.view("right"), json!({"active":"","tabs":[],"windows":[],"split":[]}));
    }

    #[test]
    fn a_split_shows_together_and_comes_back() {
        let mut m = layout();
        assert_eq!(m.shown("left"), ["c"]);
        m.beside("a", "c").unwrap();
        assert_eq!(m.shown("left"), ["c", "a"]);
        assert_eq!(m.active("left").as_deref(), Some("a"));
        assert_eq!(m.view("left")["split"], json!(["c", "a"]));
        // Another tab shows alone, without ending the split.
        m.select("b").unwrap();
        assert_eq!(m.shown("left"), ["b"]);
        m.select("c").unwrap();
        assert_eq!(m.shown("left"), ["c", "a"]);
        m.beside("b", "a").unwrap();
        assert_eq!(m.shown("left"), ["c", "a", "b"]);
        m.alone("a").unwrap();
        assert_eq!(m.shown("left"), ["a"]);
        m.select("b").unwrap();
        assert_eq!(m.shown("left"), ["c", "b"]);
        m.alone("b").unwrap();
        assert_eq!(m.view("left")["split"], json!([]));
        // Two tabs that show elsewhere start a new split.
        m.add("left", "e", "Epsilon").unwrap();
        m.beside("a", "b").unwrap();
        m.beside("e", "c").unwrap();
        assert_eq!(m.shown("left"), ["c", "e"]);
        assert!(m.shown("missing").is_empty());
    }

    #[test]
    fn a_split_marks_nothing_on_screen_unread() {
        let mut m = layout();
        m.status("a", 7);
        m.beside("b", "a").unwrap();
        m.status("a", 7);
        m.status("c", 7);
        let tabs = m.view("left")["tabs"].clone();
        assert_eq!(tabs[0]["unread"], false);
        assert_eq!(tabs[0]["alert"], false);
        assert_eq!(tabs[2]["unread"], true);
        m.select("c").unwrap();
        m.status("a", 7);
        assert_eq!(m.view("left")["tabs"][0]["unread"], true);
        assert_eq!(m.view("left")["tabs"][0]["count"], 1);
        m.select("b").unwrap();
        assert_eq!(m.view("left")["tabs"][0]["unread"], false);
        assert_eq!(m.view("left")["tabs"][0]["count"], 0);
    }

    #[test]
    fn leaving_tabs_shrink_the_split() {
        let mut m = layout();
        m.beside("b", "a").unwrap();
        m.beside("c", "b").unwrap();
        m.select("b").unwrap();
        // Its neighbour in the split takes over, not the tab to the right.
        m.move_to("c", "left", "a").unwrap();
        m.move_to("b", "right", "").unwrap();
        assert_eq!(m.shown("left"), ["a", "c"]);
        assert_eq!(m.active("left").as_deref(), Some("c"));
        assert_eq!(m.shown("right"), ["b"]);
        m.remove("c").unwrap();
        assert_eq!(m.shown("left"), ["a"]);
        assert_eq!(m.view("left")["split"], json!([]));
    }

    #[test]
    fn a_split_has_a_limit() {
        let mut m = layout();
        for id in ["e", "f"] {
            m.add("left", id, id).unwrap();
        }
        for id in ["b", "c", "e"] {
            m.beside(id, "a").unwrap();
        }
        assert!(m.beside("f", "a").is_err());
        assert!(m.beside("a", "f").is_err());
        assert_eq!(m.shown("left"), ["a", "b", "c", "e"]);
        assert_eq!(m.active("left").as_deref(), Some("e"));
    }

    #[test]
    fn reordering_keeps_selection() {
        let mut m = layout();
        m.move_to("a", "left", "c").unwrap();
        assert_eq!(m.ids("left"), ["b", "a", "c"]);
        m.move_to("c", "left", "b").unwrap();
        m.move_to("b", "left", "").unwrap();
        m.move_to("b", "left", "b").unwrap();
        assert_eq!(m.ids("left"), ["c", "a", "b"]);
        assert_eq!(m.active("left").as_deref(), Some("c"));
    }

    #[test]
    fn detach_and_merge_activate_arrivals() {
        let mut m = layout();
        m.move_to("c", "new", "").unwrap();
        assert_eq!(m.groups(), ["left", "right", "new"]);
        assert_eq!(m.group("c").as_deref(), Some("new"));
        assert_eq!(m.active("left").as_deref(), Some("b"));
        m.move_to("a", "right", "d").unwrap();
        assert_eq!(m.active("left").as_deref(), Some("b"));
        assert_eq!(m.ids("right"), ["a", "d"]);
        m.move_to("b", "right", "d").unwrap();
        assert_eq!(m.groups(), ["right", "new"]);
        assert_eq!(m.ids("right"), ["a", "b", "d"]);
        assert_eq!(m.active("right").as_deref(), Some("b"));
    }

    #[test]
    fn errors_leave_layout_unchanged() {
        let original = layout();
        let mut m = original.clone();
        for result in [
            m.add("new", "a", "Duplicate"),
            m.add("", "e", "Empty group"),
            m.add("left", "", "Empty tab"),
            m.add("left", "a\0", "Control"),
            m.move_to("a", " ", ""),
            m.move_to("a", "new", "missing"),
            m.move_to("a", "right", "a"),
            m.move_to("a", "left", "d"),
            m.move_to("missing", "new", ""),
            m.select("missing"),
            m.beside("a", "a"),
            m.beside("a", "d"),
            m.beside("a", "missing"),
            m.beside("missing", "a"),
            m.alone("missing"),
            m.remove("missing"),
        ] {
            assert!(result.is_err());
        }
        assert_eq!(m.groups(), original.groups());
        for group in m.groups() {
            assert_eq!(m.view(&group), original.view(&group));
        }
    }
}
