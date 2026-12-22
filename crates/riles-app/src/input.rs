//! Keyboard and mouse shortcuts.

use crate::app::{Action, Cursor};
use eframe::egui::{self, Event, Key, PointerButton};

pub fn shortcuts(ctx: &egui::Context, dialog_open: bool) -> Vec<Action> {
    let mut actions = Vec::new();
    // Leave keys alone while a text field, dialog or menu is using them.
    if dialog_open || ctx.egui_wants_keyboard_input() || egui::Popup::is_any_open(ctx) {
        return actions;
    }
    ctx.input(|input| {
        if input.pointer.button_pressed(PointerButton::Extra1) {
            actions.push(Action::Back);
        }
        if input.pointer.button_pressed(PointerButton::Extra2) {
            actions.push(Action::Forward);
        }
        for event in &input.events {
            match event {
                Event::Copy => actions.push(Action::Copy),
                Event::Cut => actions.push(Action::Cut),
                Event::Paste(text) => actions.push(Action::PasteShortcut(text.clone())),
                Event::Key {
                    key,
                    pressed: true,
                    repeat,
                    modifiers,
                    ..
                } => actions.extend(key_action(*key, *modifiers, *repeat)),
                _ => {}
            }
        }
    });
    actions
}

fn key_action(key: Key, modifiers: egui::Modifiers, repeat: bool) -> Option<Action> {
    let move_to = |to| {
        Some(Action::MoveCursor {
            to,
            extend: modifiers.shift,
        })
    };
    match key {
        Key::ArrowLeft if modifiers.alt => Some(Action::Back),
        Key::ArrowRight if modifiers.alt => Some(Action::Forward),
        Key::ArrowUp if modifiers.alt => Some(Action::Up),
        Key::ArrowUp => move_to(Cursor::Up),
        Key::ArrowDown => move_to(Cursor::Down),
        Key::Home => move_to(Cursor::First),
        Key::End => move_to(Cursor::Last),
        // Holding these down must not repeat the action.
        _ if repeat => None,
        Key::Enter => Some(Action::Open),
        Key::Backspace => Some(Action::Up),
        Key::Delete => Some(Action::Trash),
        Key::F2 => Some(Action::AskRename),
        Key::F5 => Some(Action::Refresh),
        Key::A if modifiers.command => Some(Action::SelectAll),
        Key::N if modifiers.command && modifiers.shift => Some(Action::AskNewFolder),
        Key::Escape => Some(Action::ClearSelection),
        _ => None,
    }
}
