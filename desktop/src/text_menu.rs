//! The browser's own right-click menu: only in text fields, and only what edits text there.
//! Back, Refresh, Save as, Print and the like have no place in an app window. Mist's own menus
//! are drawn by the pages, or by the desktop for tabs.
use tauri::{plugin::TauriPlugin, Wry};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Item {
    Separator,
    Edits,
    Other,
}

/// Which items stay: those that edit text, and a separator only between two of them.
fn kept(items: &[Item]) -> Vec<bool> {
    let mut keep = vec![false; items.len()];
    let (mut any, mut separator) = (false, None);
    for (i, item) in items.iter().enumerate() {
        match item {
            Item::Separator => separator = Some(i),
            Item::Edits => {
                keep[i] = true;
                if let Some(at) = separator.take().filter(|_| any) {
                    keep[at] = true;
                }
                any = true;
            }
            Item::Other => {}
        }
    }
    keep
}

/// Applies to every page of the app, also to those opened later.
pub fn plugin() -> TauriPlugin<Wry> {
    tauri::plugin::Builder::new("text-menu")
        .on_webview_ready(|webview| {
            if webview.with_webview(|view| native::limit(&view)).is_err() {
                crate::debug("Could not limit the browser menu");
            }
        })
        .build()
}

#[cfg(windows)]
mod native {
    use super::{kept, Item};
    use webview2_com::{
        take_pwstr, ContextMenuRequestedEventHandler,
        Microsoft::Web::WebView2::Win32::{
            ICoreWebView2ContextMenuRequestedEventArgs, ICoreWebView2_11, COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND,
            COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_SEPARATOR,
        },
    };
    use windows::core::{Interface, Result, BOOL, PWSTR};

    fn edits(name: &str) -> bool {
        matches!(
            name,
            "undo" | "redo" | "cut" | "copy" | "paste" | "pasteAndMatchStyle" | "selectAll" | "emoji"
        ) || name.to_ascii_lowercase().contains("spell")
    }

    /// Whether anything is left to show.
    unsafe fn trim(args: &ICoreWebView2ContextMenuRequestedEventArgs) -> Result<bool> {
        let mut editable = BOOL::default();
        args.ContextMenuTarget()?.IsEditable(&mut editable)?;
        if !editable.as_bool() {
            return Ok(false);
        }
        let menu = args.MenuItems()?;
        let mut count = 0;
        menu.Count(&mut count)?;
        let mut items = Vec::new();
        for i in 0..count {
            let item = menu.GetValueAtIndex(i)?;
            let mut kind = COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND::default();
            item.Kind(&mut kind)?;
            let mut name = PWSTR::null();
            item.Name(&mut name)?;
            let name = take_pwstr(name);
            items.push(if kind == COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_SEPARATOR {
                Item::Separator
            } else if edits(&name) {
                Item::Edits
            } else {
                Item::Other
            });
        }
        let keep = kept(&items);
        // From the end, so the numbers before it stay right.
        for i in (0..count).rev().filter(|i| !keep[*i as usize]) {
            menu.RemoveValueAtIndex(i)?;
        }
        Ok(keep.contains(&true))
    }

    pub fn limit(view: &tauri::webview::PlatformWebview) {
        let added = unsafe {
            view.controller()
                .CoreWebView2()
                .and_then(|core| core.cast::<ICoreWebView2_11>())
                .and_then(|core| {
                    let handler = ContextMenuRequestedEventHandler::create(Box::new(|_, args| {
                        if let Some(args) = args {
                            if !trim(&args).unwrap_or(false) {
                                args.SetHandled(true)?;
                            }
                        }
                        Ok(())
                    }));
                    core.add_ContextMenuRequested(&handler, &mut 0)
                })
        };
        if added.is_err() {
            crate::debug("This WebView2 cannot limit its menu");
        }
    }
}

#[cfg(target_os = "linux")]
mod native {
    use super::{kept, Item};
    use webkit2gtk::{ContextMenuAction as Action, ContextMenuExt, ContextMenuItemExt, HitTestResultExt, WebViewExt};

    fn edits(action: Action) -> bool {
        matches!(
            action,
            Action::Cut
                | Action::Copy
                | Action::Paste
                | Action::PasteAsPlainText
                | Action::Delete
                | Action::SelectAll
                | Action::InputMethods
                | Action::Unicode
                | Action::InsertEmoji
                | Action::SpellingGuess
                | Action::NoGuessesFound
                | Action::IgnoreSpelling
                | Action::LearnSpelling
                | Action::IgnoreGrammar
        )
    }

    pub fn limit(view: &tauri::webview::PlatformWebview) {
        view.inner().connect_context_menu(|_, menu, _, hit| {
            if !hit.context_is_editable() {
                return true; // No menu.
            }
            let items = menu.items();
            let keep = kept(
                &items
                    .iter()
                    .map(|item| {
                        if item.is_separator() {
                            Item::Separator
                        } else if edits(item.stock_action()) {
                            Item::Edits
                        } else {
                            Item::Other
                        }
                    })
                    .collect::<Vec<_>>(),
            );
            for (item, _) in items.iter().zip(&keep).filter(|(_, keep)| !**keep) {
                menu.remove(item);
            }
            !keep.contains(&true)
        });
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod native {
    pub fn limit(_: &tauri::webview::PlatformWebview) {}
}

#[cfg(test)]
mod tests {
    use super::{
        kept,
        Item::{Edits, Other, Separator},
    };

    #[test]
    fn only_editing_items_stay_with_separators_between_them() {
        assert_eq!(kept(&[Other, Other, Separator, Other]), [false; 4]);
        assert_eq!(
            kept(&[Other, Separator, Edits, Separator, Other, Separator, Edits, Edits, Separator, Other]),
            [false, false, true, false, false, true, true, true, false, false]
        );
        assert_eq!(kept(&[]), Vec::<bool>::new());
    }
}
