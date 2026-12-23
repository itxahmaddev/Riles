//! The entries Explorer's shell extensions add to a right click menu, loaded when the
//! "Show more options" submenu is first opened. Nothing here waits for a handler.

use eframe::egui;
use riles_shell::context_menu::{FILES_OWN_VERBS, Menu, MenuItem, Options, Pending, Target};
use std::collections::HashMap;
use std::path::PathBuf;

/// What a menu is about: the items, or the folder itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum About {
    Items(Vec<PathBuf>),
    Folder(PathBuf),
}

pub enum Entries {
    Loading,
    Ready(Vec<Item>),
    Failed(String),
}

#[derive(Clone)]
pub struct Item {
    pub data: MenuItem,
    pub icon: Option<egui::TextureHandle>,
}

struct Submenu {
    pending: Option<Pending<Vec<MenuItem>>>,
    entries: Entries,
}

pub struct ShellMenu {
    pub about: About,
    opening: Option<Pending<Menu>>,
    menu: Option<Menu>,
    pub entries: Entries,
    submenus: HashMap<u32, Submenu>,
}

/// Leaves out what Riles offers itself, and the separators that would then double up.
pub fn filtered(items: &[MenuItem]) -> Vec<MenuItem> {
    let mut kept: Vec<MenuItem> = Vec::new();
    for item in items {
        let own = item.verb.as_deref().is_some_and(|verb| {
            FILES_OWN_VERBS
                .iter()
                .any(|own| own.eq_ignore_ascii_case(verb))
        });
        if own || (item.separator && kept.last().is_none_or(|last| last.separator)) {
            continue;
        }
        kept.push(item.clone());
    }
    if kept.last().is_some_and(|last| last.separator) {
        kept.pop();
    }
    kept
}

fn ready(ctx: &egui::Context, items: &[MenuItem]) -> Entries {
    Entries::Ready(
        filtered(items)
            .into_iter()
            .map(|data| {
                let icon = data.icon.as_ref().map(|icon| {
                    let size = [icon.width as usize, icon.height as usize];
                    let image = egui::ColorImage::from_rgba_unmultiplied(size, &icon.rgba);
                    ctx.load_texture("shell-menu", image, egui::TextureOptions::LINEAR)
                });
                Item { data, icon }
            })
            .collect(),
    )
}

impl ShellMenu {
    pub fn open(about: About, extended: bool) -> Self {
        let target = match &about {
            About::Items(paths) => Target::Items(paths.clone()),
            About::Folder(folder) => Target::Background(folder.clone()),
        };
        let options = Options {
            extended,
            ..Options::default()
        };
        let (opening, entries) = match Menu::open(target, options) {
            Ok(pending) => (Some(pending), Entries::Loading),
            Err(error) => (None, Entries::Failed(error.to_string())),
        };
        Self {
            about,
            opening,
            menu: None,
            entries,
            submenus: HashMap::new(),
        }
    }

    pub fn submenu(&self, id: u32) -> Option<&Entries> {
        self.submenus.get(&id).map(|submenu| &submenu.entries)
    }

    pub fn load_submenu(&mut self, id: u32) {
        if let Some(menu) = &self.menu {
            self.submenus.entry(id).or_insert_with(|| Submenu {
                pending: Some(menu.load_submenu(id)),
                entries: Entries::Loading,
            });
        }
    }

    /// Runs an entry, not tied to the app window so a slow handler cannot block it.
    pub fn invoke(&self, id: u32) -> Option<Pending<()>> {
        self.menu.as_ref().map(|menu| menu.invoke(id, 0))
    }

    /// Takes in answers. Returns whether some are still to come.
    pub fn poll(&mut self, ctx: &egui::Context) -> bool {
        if let Some(pending) = &mut self.opening
            && let Some(answer) = pending.poll()
        {
            self.opening = None;
            match answer {
                Ok(menu) => {
                    self.entries = ready(ctx, menu.items());
                    self.menu = Some(menu);
                }
                Err(error) => self.entries = Entries::Failed(error.to_string()),
            }
        }
        let mut waiting = self.opening.is_some();
        for submenu in self.submenus.values_mut() {
            if let Some(pending) = &mut submenu.pending {
                match pending.poll() {
                    Some(answer) => {
                        submenu.pending = None;
                        submenu.entries = match answer {
                            Ok(items) => ready(ctx, &items),
                            Err(error) => Entries::Failed(error.to_string()),
                        };
                    }
                    None => waiting = true,
                }
            }
        }
        waiting
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn riles_own_commands_are_left_out() {
        let entry = |label: &str, verb: Option<&str>| MenuItem {
            label: label.to_owned(),
            verb: verb.map(str::to_owned),
            ..Default::default()
        };
        let line = MenuItem {
            separator: true,
            ..Default::default()
        };
        let items = [
            entry("Cut", Some("cut")),
            line.clone(),
            entry("Edit", Some("edit")),
            line.clone(),
            entry("Delete", Some("DELETE")),
            line.clone(),
            entry("Scan", None),
            line,
            entry("Properties", Some("properties")),
        ];
        let kept: Vec<String> = filtered(&items).into_iter().map(|i| i.label).collect();
        assert_eq!(kept, ["Edit", "", "Scan"]);
    }
}
