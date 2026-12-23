//! Uses the real clipboard functions on a private window station, which has a clipboard of
//! its own, so the user's is never touched. Keep this the only test in the file: the
//! station belongs to the whole process.
#![cfg(windows)]

use riles_shell::context_menu::{Menu, Options, Target};
use riles_shell::{DropEffect, clipboard};
use std::path::PathBuf;
use windows::Win32::System::StationsAndDesktops::{
    CreateDesktopW, CreateWindowStationW, DESKTOP_CONTROL_FLAGS, SetProcessWindowStation,
    SetThreadDesktop,
};
use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, WINDOW_EX_STYLE, WINDOW_STYLE};
use windows::core::{PCWSTR, w};

const ALL_ACCESS: u32 = 0x1000_0000;

/// A window on a station of its own, or `None` if Windows does not allow one.
fn private_window() -> Option<isize> {
    // SAFETY: plain creation calls; the objects live until the process ends.
    unsafe {
        let station = CreateWindowStationW(PCWSTR::null(), 0, ALL_ACCESS, None).ok()?;
        SetProcessWindowStation(station).ok()?;
        let desktop = CreateDesktopW(
            // Where new threads of a process start.
            w!("Default"),
            None,
            None,
            DESKTOP_CONTROL_FLAGS(0),
            ALL_ACCESS,
            None,
        )
        .ok()?;
        SetThreadDesktop(desktop).ok()?;
        let window = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("STATIC"),
            None,
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            None,
            None,
            None,
            None,
        )
        .ok()?;
        Some(window.0 as isize)
    }
}

#[test]
fn files_round_trip_through_the_clipboard() {
    let Some(window) = private_window() else {
        eprintln!("no private window station: clipboard not tested");
        return;
    };
    let paths = vec![
        PathBuf::from(r"C:\riles test\a.txt"),
        PathBuf::from(r"C:\riles test\ü"),
    ];
    assert!(clipboard::write_files(0, &paths, DropEffect::Copy).is_err());

    for effect in [DropEffect::Copy, DropEffect::Move] {
        let sequence = clipboard::write_files(window, &paths, effect).unwrap();
        assert!(clipboard::has_files());
        let read = clipboard::read_files(window).unwrap().unwrap();
        assert_eq!((read.paths, read.effect), (paths.clone(), effect));
        assert!(!clipboard::clear_if_unchanged(window, sequence.wrapping_sub(1)).unwrap());
    }

    let sequence = clipboard::read_files(window).unwrap().unwrap().sequence;
    assert!(clipboard::clear_if_unchanged(window, sequence).unwrap());
    assert_eq!(clipboard::read_files(window).unwrap(), None);

    // The whole way through the shell: its own "copy" command fills the private clipboard.
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("copied.txt");
    std::fs::write(&file, "x").unwrap();
    let menu = Menu::open(Target::Items(vec![file.clone()]), Options::default())
        .unwrap()
        .wait()
        .unwrap();
    let copy = menu
        .items()
        .iter()
        .find(|item| item.verb.as_deref() == Some("copy"))
        .and_then(|item| item.id)
        .unwrap();
    menu.invoke(copy, 0).wait().unwrap();
    let read = clipboard::read_files(window).unwrap().unwrap();
    assert_eq!(read.effect, DropEffect::Copy);
    assert_eq!(read.paths.len(), 1);
    assert_eq!(read.paths[0].file_name(), file.file_name());

    menu.invoke_verb("cut", 0).wait().unwrap();
    let read = clipboard::read_files(window).unwrap().unwrap();
    assert_eq!(read.effect, DropEffect::Move);
    assert!(file.exists());
}
