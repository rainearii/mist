use super::qss::Node;
use super::{Widget, Widgets};

const WIDGET: &[&str] = &["QWidget", "QObject"];

fn frame(chain: &mut Vec<Node>) {
    chain.push(Node::new(WIDGET, "MainFrame"));
    chain.extend((0..3).map(|_| Node::new(WIDGET, "")));
}

pub(super) fn dock_nodes(profile: &str, name: &str, floating: bool) -> [Node; 2] {
    [
        Node::new(
            &["TDockWidget", "QDockWidget", "QWidget", "QObject"],
            format!("dockWindow_{profile}_{name}"),
        )
        .with("floating", floating.to_string()),
        window(),
    ]
}

fn window() -> Node {
    Node::new(&["mudlet", "QMainWindow", "QWidget", "QObject"], "main_window")
}

impl Widgets {
    fn main_chain(&self, chain: &mut Vec<Node>) {
        let profile = self.profile_name();
        chain.push(Node::new(&["TMainConsole", "TConsole", "QWidget", "QObject"], profile).with("HostName", profile));
        chain.push(Node::new(&["QSplitter", "QFrame", "QWidget", "QObject"], ""));
        chain.push(Node::new(WIDGET, ""));
        chain.push(Node::new(WIDGET, ""));
        chain.push(window());
    }

    fn dock_chain(&self, chain: &mut Vec<Node>, name: &str, floating: bool) {
        let profile = self.profile_name();
        chain.push(Node::new(
            &["TConsole", "QWidget", "QObject"],
            format!("dockWindowConsole_{profile}_{name}"),
        ));
        chain.extend(dock_nodes(profile, name, floating));
    }

    fn containers<'a>(&'a self, chain: &mut Vec<Node>, mut name: &'a str) {
        for _ in 0..=self.items.len() {
            if name.is_empty() || name == "main" {
                break;
            }
            let Some(item) = self.items.get(name) else {
                if let Some(dock) = self.doomed.get(name) {
                    return self.dock_chain(chain, &dock.name, dock.floating);
                }
                break;
            };
            match item.kind {
                "userwindow" => return self.dock_chain(chain, name, item.dock == "floating"),
                "scrollbox" => {
                    chain.push(Node::new(&["TScrollBoxWidget", "QWidget", "QObject"], ""));
                    chain.push(Node::new(WIDGET, "qt_scrollarea_viewport"));
                    chain.push(Node::new(
                        &[
                            "TScrollBox",
                            "QScrollArea",
                            "QAbstractScrollArea",
                            "QFrame",
                            "QWidget",
                            "QObject",
                        ],
                        name,
                    ));
                    name = &item.parent;
                }
                _ => break,
            }
        }
        frame(chain);
        self.main_chain(chain);
    }

    pub(crate) fn label_chain(&self, name: &str, item: &Widget) -> Vec<Node> {
        let mut node = Node::new(
            &["TLabel", "QLabel", "QFrame", "QWidget", "QObject"],
            format!("label_{}_{name}", self.profile_name()),
        );
        if !item.text.is_empty() || item.text_assigned {
            node = node.with("text", &item.text);
        }
        let mut chain = vec![node];
        self.containers(&mut chain, &item.parent);
        chain
    }

    pub(crate) fn command_chain(&self, name: &str, item: &Widget) -> Vec<Node> {
        let mut chain = vec![Node::new(
            &[
                "TCommandLine",
                "QPlainTextEdit",
                "QAbstractScrollArea",
                "QFrame",
                "QWidget",
                "QObject",
            ],
            format!("commandLine_{}_{name}", self.profile_name()),
        )];
        self.containers(&mut chain, &item.parent);
        chain
    }

    pub(crate) fn console_chain(&self, name: &str, pane: bool) -> Vec<Node> {
        let profile = self.profile_name();
        let mut chain = Vec::new();
        if pane {
            chain.push(Node::new(
                &["TTextEdit", "QWidget", "QObject"],
                format!("upperPane_{profile}_{name}"),
            ));
            chain.push(Node::new(
                &["TSplitter", "QSplitter", "QFrame", "QWidget", "QObject"],
                format!("splitter_{profile}_{name}"),
            ));
            chain.push(Node::new(WIDGET, "layer"));
            chain.push(Node::new(WIDGET, "MainDisplay"));
            frame(&mut chain);
        }
        if name == "main" {
            self.main_chain(&mut chain);
        } else if let Some(item) = self.items.get(name) {
            if item.kind == "userwindow" {
                self.dock_chain(&mut chain, name, item.dock == "floating");
            } else {
                chain.push(Node::new(&["TConsole", "QWidget", "QObject"], name));
                self.containers(&mut chain, &item.parent);
            }
        }
        chain
    }
}
