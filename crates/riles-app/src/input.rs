//! Keyboard and mouse shortcuts, matching the ones Files uses.

use crate::app::{Action, ArchiveAction, Cursor};
use crate::settings::Layout;
use eframe::egui::{self, Event, Key, Modifiers, PointerButton};

/// `pasted_text` remembers that egui already reported the Ctrl+V being held.
pub fn shortcuts(ctx: &egui::Context, dialog_open: bool, pasted_text: &mut bool) -> Vec<Action> {
    let mut actions = Vec::new();
    if dialog_open {
        return actions;
    }
    // Leave keys alone while a text field or menu is using them.
    let typing = ctx.egui_wants_keyboard_input() || egui::Popup::is_any_open(ctx);
    ctx.input(|input| {
        if input.pointer.button_pressed(PointerButton::Extra1) {
            actions.push(Action::Back);
        }
        if input.pointer.button_pressed(PointerButton::Extra2) {
            actions.push(Action::Forward);
        }
        for event in &input.events {
            match event {
                Event::Key {
                    key,
                    pressed: true,
                    repeat,
                    modifiers,
                    ..
                } => {
                    if let Some(action) = window_action(*key, *modifiers, *repeat) {
                        actions.push(action);
                    } else if !typing {
                        actions.extend(view_action(*key, *modifiers, *repeat));
                    }
                }
                // egui turns the press of Ctrl+V into a paste of text, and says nothing
                // when the clipboard holds only files, as after copying in Explorer. The
                // release still arrives.
                Event::Key {
                    key: Key::V | Key::Insert,
                    pressed: false,
                    modifiers,
                    ..
                } => {
                    let done = std::mem::take(pasted_text);
                    let insert = matches!(
                        event,
                        Event::Key {
                            key: Key::Insert,
                            ..
                        }
                    );
                    let asked = if insert {
                        modifiers.shift
                    } else {
                        modifiers.command && !modifiers.alt
                    };
                    if asked && !done && !typing {
                        actions.push(paste(!insert && modifiers.shift));
                    }
                }
                _ if typing => {}
                Event::Copy => actions.push(Action::Copy),
                // egui also reports Shift+Delete as "cut"; it must not move files by surprise.
                Event::Cut if !input.modifiers.shift => actions.push(Action::Cut),
                Event::Paste(_) => {
                    *pasted_text = true;
                    let selection = input.modifiers.command && input.modifiers.shift;
                    actions.push(paste(selection));
                }
                Event::Text(text)
                    if !input.modifiers.command
                        && !input.modifiers.alt
                        && !text.trim().is_empty() =>
                {
                    actions.push(Action::TypeAhead(text.clone()));
                }
                _ => {}
            }
        }
    });
    actions
}

fn paste(into_selection: bool) -> Action {
    if into_selection {
        Action::PasteIntoSelection
    } else {
        Action::Paste
    }
}

/// Shortcuts that work even while typing.
fn window_action(key: Key, m: Modifiers, repeat: bool) -> Option<Action> {
    if repeat {
        return None;
    }
    let ctrl = m.command && !m.alt && !m.shift;
    let ctrl_shift = m.command && m.shift && !m.alt;
    match key {
        Key::T if ctrl => Some(Action::NewTab),
        Key::T if ctrl_shift => Some(Action::ReopenTab),
        Key::T if m.command && m.alt => Some(Action::ToggleTheme),
        Key::W | Key::F4 if ctrl => Some(Action::CloseCurrentTab),
        Key::W if ctrl_shift => Some(Action::CloseAllTabs),
        Key::W if m.command && m.alt => Some(Action::CloseActivePane),
        Key::K if ctrl_shift => Some(Action::DuplicateTab),
        Key::Tab if ctrl => Some(Action::CycleTab(1)),
        Key::Tab if ctrl_shift => Some(Action::CycleTab(-1)),
        Key::N if ctrl => Some(Action::NewWindow),
        Key::L if ctrl => Some(Action::EditPath),
        Key::D if m.alt && !m.command => Some(Action::EditPath),
        Key::F if ctrl => Some(Action::FocusSearch),
        Key::F3 => Some(Action::FocusSearch),
        Key::P if ctrl_shift => Some(Action::CommandPalette),
        Key::Comma if ctrl => Some(Action::OpenSettings),
        Key::F11 => Some(Action::ToggleFullScreen),
        _ => None,
    }
}

/// Shortcuts that act on the file view.
fn view_action(key: Key, m: Modifiers, repeat: bool) -> Option<Action> {
    let move_to = |to| {
        Some(Action::MoveCursor {
            to,
            extend: m.shift,
        })
    };
    match key {
        Key::ArrowLeft if m.alt => Some(Action::Back),
        Key::ArrowRight if m.alt => Some(Action::Forward),
        Key::ArrowUp if m.alt => Some(Action::Up),
        Key::ArrowRight if m.command && m.shift => Some(Action::FocusOtherPane),
        Key::ArrowUp => move_to(Cursor::Up),
        Key::ArrowDown => move_to(Cursor::Down),
        Key::ArrowLeft => move_to(Cursor::Left),
        Key::ArrowRight => move_to(Cursor::Right),
        Key::Home => move_to(Cursor::First),
        Key::End => move_to(Cursor::Last),
        Key::Plus | Key::Equals if m.command => Some(Action::IconSize(1)),
        Key::Minus if m.command => Some(Action::IconSize(-1)),
        // Holding these down must not repeat the action.
        _ if repeat => None,
        Key::Enter if m.alt => Some(Action::Properties),
        Key::Enter => Some(Action::Open),
        Key::Backspace => Some(Action::Back),
        Key::Delete if !m.shift => Some(Action::Trash),
        Key::D if m.command => Some(Action::Trash),
        Key::F2 => Some(Action::AskRename),
        Key::F5 => Some(Action::Refresh),
        Key::R if m.command => Some(Action::Refresh),
        Key::A if m.command => Some(Action::SelectAll),
        Key::Z if m.command && !m.shift && !m.alt => Some(Action::Undo),
        Key::Y if m.command && !m.shift && !m.alt => Some(Action::Redo),
        Key::E if m.command && m.shift => Some(Action::Archive(ArchiveAction::ExtractSmart)),
        Key::E if m.command && !m.alt => Some(Action::Archive(ArchiveAction::AskExtract)),
        Key::N if m.command && m.shift => Some(Action::AskNewFolder),
        Key::C if m.command && m.shift => Some(Action::CopyPath),
        Key::H if m.command => Some(Action::ToggleHidden),
        Key::B if m.command && m.shift => Some(Action::ToggleToolbar),
        Key::B if m.command => Some(Action::ToggleSidebar),
        Key::I if m.command && m.alt => Some(Action::ToggleInfoPane),
        Key::S if m.command && m.shift => Some(Action::ToggleDualPane),
        Key::V if m.alt && m.shift => Some(Action::ToggleDualPane),
        Key::F if m.command && m.shift => Some(Action::ToggleFilter),
        Key::Backtick if m.command => Some(Action::OpenTerminal),
        Key::Num1 if m.command && m.shift => Some(Action::SetLayout(Layout::Details)),
        Key::Num2 if m.command && m.shift => Some(Action::SetLayout(Layout::List)),
        Key::Num4 if m.command && m.shift => Some(Action::SetLayout(Layout::Grid)),
        Key::Num5 if m.command && m.shift => Some(Action::SetLayout(Layout::Columns)),
        Key::Escape => Some(Action::ClearSelection),
        _ => None,
    }
}
