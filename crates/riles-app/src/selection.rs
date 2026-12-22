//! Which items are selected. Items are remembered by path, so sorting keeps the selection.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

#[derive(Default)]
pub struct Selection {
    paths: HashSet<PathBuf>,
    /// Where a Shift range starts.
    anchor: Option<PathBuf>,
    /// The item the keyboard moves from.
    lead: Option<PathBuf>,
}

impl Selection {
    pub fn contains(&self, path: &Path) -> bool {
        self.paths.contains(path)
    }

    pub fn len(&self) -> usize {
        self.paths.len()
    }

    pub fn lead(&self) -> Option<&Path> {
        self.lead.as_deref()
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Selects exactly these items.
    pub fn set(&mut self, paths: impl IntoIterator<Item = PathBuf>) {
        self.clear();
        for path in paths {
            self.anchor.get_or_insert_with(|| path.clone());
            self.lead = Some(path.clone());
            self.paths.insert(path);
        }
    }

    /// Applies a click on `rows[index]`, where `rows` are the shown items from top to bottom.
    pub fn click(&mut self, rows: &[&Path], index: usize, ctrl: bool, shift: bool) {
        let Some(&clicked) = rows.get(index) else {
            return;
        };
        let anchor = self
            .anchor
            .as_deref()
            .and_then(|anchor| rows.iter().position(|row| *row == anchor));
        match anchor {
            Some(anchor) if shift => {
                if !ctrl {
                    self.paths.clear();
                }
                let range = anchor.min(index)..=anchor.max(index);
                self.paths
                    .extend(rows[range].iter().map(|p| p.to_path_buf()));
            }
            _ => {
                if !ctrl {
                    self.paths.clear();
                }
                if !self.paths.insert(clicked.to_path_buf()) {
                    self.paths.remove(clicked);
                }
                self.anchor = Some(clicked.to_path_buf());
            }
        }
        self.lead = Some(clicked.to_path_buf());
    }

    /// Drops selected items that fail the test, for example ones that no longer exist.
    pub fn retain(&mut self, keep: impl Fn(&Path) -> bool) {
        self.paths.retain(|path| keep(path));
        self.anchor = self.anchor.take().filter(|path| keep(path));
        self.lead = self.lead.take().filter(|path| keep(path));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn click_ctrl_and_shift() {
        let rows = [
            Path::new("a"),
            Path::new("b"),
            Path::new("c"),
            Path::new("d"),
        ];
        let mut selection = Selection::default();
        selection.click(&rows, 1, false, false);
        assert_eq!(selection.len(), 1);
        selection.click(&rows, 3, false, true);
        assert_eq!(selection.len(), 3);
        selection.click(&rows, 0, false, true);
        assert_eq!(selection.len(), 2);
        selection.click(&rows, 3, true, false);
        assert_eq!(selection.len(), 3);
        selection.click(&rows, 3, true, false);
        assert_eq!(selection.len(), 2);
        selection.click(&rows, 2, false, false);
        assert!(selection.contains(rows[2]) && selection.len() == 1);
    }
}
