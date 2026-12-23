//! Drag and drop. Views note where folders are on screen; the window's drop target looks
//! there to answer the drag, and the app carries out the drop afterwards.

use crate::location;
use eframe::egui::{Pos2, Rect, pos2};
use riles_shell::DropEffect;
use riles_shell::dragdrop::{DragEvent, DragInfo};
use std::path::{Path, PathBuf};
use std::time::Instant;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Folder(PathBuf),
    /// Dropped files get this tag.
    Tag(String),
    RecycleBin,
}

pub struct Zone {
    pub rect: Rect,
    pub target: Target,
    /// Set on tabs, which are switched to when a drag rests on them.
    pub tab: Option<usize>,
}

/// A finished drop, waiting to be carried out.
pub struct Dropped {
    pub paths: Vec<PathBuf>,
    pub target: Target,
    pub effect: DropEffect,
    /// Dragged with the right button: ask what to do.
    pub ask: bool,
}

#[derive(Default)]
pub struct State {
    /// Rebuilt every frame; later ones lie on top.
    pub zones: Vec<Zone>,
    /// Set while a dialog is open.
    pub blocked: bool,
    /// The zone under a drag, for the highlight.
    pub hover: Option<Rect>,
    pub hover_tab: Option<(usize, Instant)>,
    pub dropped: Vec<Dropped>,
    /// Files to drag out, taken by the window when it starts the drag.
    pub outgoing: Vec<PathBuf>,
    /// A drag out has ended, so the folders may have changed.
    pub finished: bool,
    pub failed: Option<String>,
}

impl State {
    pub fn zone_at(&self, at: Pos2) -> Option<&Zone> {
        self.zones.iter().rev().find(|zone| zone.rect.contains(at))
    }
}

fn first_allowed(info: &DragInfo, wanted: &[DropEffect]) -> DropEffect {
    wanted
        .iter()
        .copied()
        .find(|&effect| info.allowed.contains(effect))
        .unwrap_or_default()
}

/// What dropping the files on `target` would do.
pub fn decide(info: &DragInfo, target: &Target) -> DropEffect {
    use DropEffect::{Copy, Link, Move, None};
    match target {
        Target::Folder(folder) => {
            let effect = if location::is_ftp(folder) {
                first_allowed(info, &[Copy])
            } else if location::is_remote(folder) || crate::app::pane::is_virtual(folder) {
                None
            } else {
                info.default_effect(folder)
            };
            // Creating shortcuts is not supported.
            if effect == Link {
                return None;
            }
            // The right button asks afterwards, so promise the harmless answer.
            if info.right_button && effect != None {
                return first_allowed(info, &[Copy, Move]);
            }
            effect
        }
        Target::Tag(_) => first_allowed(info, &[Copy, Link]),
        Target::RecycleBin => first_allowed(info, &[Move]),
    }
}

/// Answers the window's drop target. `scale` is the pixels in one point.
pub fn handle(state: &mut State, event: &DragEvent, scale: f32) -> DropEffect {
    let (info, drop) = match event {
        DragEvent::Over(info) => (info, false),
        DragEvent::Drop(info) => (info, true),
        DragEvent::Leave => {
            state.hover = Option::None;
            state.hover_tab = Option::None;
            return DropEffect::None;
        }
    };
    let at = pos2(info.x as f32 / scale, info.y as f32 / scale);
    let found = (!state.blocked)
        .then(|| state.zone_at(at))
        .flatten()
        .map(|zone| (zone.rect, zone.target.clone(), zone.tab));
    let Some((rect, target, tab)) = found else {
        state.hover = Option::None;
        state.hover_tab = Option::None;
        return DropEffect::None;
    };
    let effect = decide(info, &target);
    state.hover = (!drop && effect != DropEffect::None).then_some(rect);
    match tab {
        Some(tab) if !drop => {
            if state.hover_tab.is_none_or(|(old, _)| old != tab) {
                state.hover_tab = Some((tab, Instant::now()));
            }
        }
        _ => state.hover_tab = Option::None,
    }
    if drop && effect != DropEffect::None {
        let ask = info.right_button && matches!(target, Target::Folder(ref f) if usable(f));
        state.dropped.push(Dropped {
            paths: info.paths.clone(),
            target,
            effect,
            ask,
        });
    }
    effect
}

/// Whether files can be moved into the folder.
fn usable(folder: &Path) -> bool {
    !location::is_remote(folder) && !crate::app::pane::is_virtual(folder)
}

#[cfg(test)]
mod tests {
    use super::*;
    use riles_shell::dragdrop::Allowed;

    fn info(x: i32) -> DragInfo {
        DragInfo {
            paths: vec![r"C:\a\file".into()],
            x,
            y: 10,
            ctrl: false,
            shift: false,
            alt: false,
            right_button: false,
            allowed: Allowed::ALL,
            preferred: DropEffect::None,
        }
    }

    #[test]
    fn drops_go_to_the_topmost_zone() {
        let zone = |x: f32, target| Zone {
            rect: Rect::from_min_max(pos2(x, 0.0), pos2(100.0, 100.0)),
            target,
            tab: Option::None,
        };
        let mut state = State {
            zones: vec![
                zone(0.0, Target::Folder(r"C:\b".into())),
                zone(50.0, Target::RecycleBin),
            ],
            ..Default::default()
        };
        // Physical pixels at 200 %.
        assert_eq!(
            handle(&mut state, &DragEvent::Over(info(40)), 2.0),
            DropEffect::Move
        );
        assert!(state.hover.is_some() && state.dropped.is_empty());
        assert_eq!(
            handle(&mut state, &DragEvent::Drop(info(140)), 2.0),
            DropEffect::Move
        );
        assert_eq!(state.dropped[0].target, Target::RecycleBin);
        state.blocked = true;
        assert_eq!(
            handle(&mut state, &DragEvent::Drop(info(40)), 2.0),
            DropEffect::None
        );
        assert_eq!(state.dropped.len(), 1);
    }

    #[test]
    fn effects_by_target() {
        let folder = |p: &str| Target::Folder(p.into());
        let mut drag = info(0);
        assert_eq!(decide(&drag, &folder(r"D:\b")), DropEffect::Copy);
        assert_eq!(decide(&drag, &folder("ftp://h/")), DropEffect::Copy);
        assert_eq!(decide(&drag, &folder(r"C:\a.zip|")), DropEffect::None);
        assert_eq!(decide(&drag, &folder("riles:home")), DropEffect::None);
        drag.alt = true;
        assert_eq!(decide(&drag, &folder(r"D:\b")), DropEffect::None);
        drag.alt = false;
        drag.right_button = true;
        assert_eq!(decide(&drag, &folder(r"C:\b")), DropEffect::Copy);
    }
}
