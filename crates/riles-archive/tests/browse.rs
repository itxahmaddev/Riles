use std::fs::{self, File};
use std::io::Write;
use std::path::Path;

use riles_archive::*;
use tempfile::tempdir;
use zip::write::SimpleFileOptions;

fn zip_of(path: &Path, names: &[&str]) {
    let mut writer = zip::ZipWriter::new(File::create(path).unwrap());
    for name in names {
        writer
            .start_file(*name, SimpleFileOptions::default())
            .unwrap();
        writer.write_all(name.as_bytes()).unwrap();
    }
    writer.finish().unwrap();
}

fn take(archive: &Path, selected: &[&str], into: &Path) -> Result<ExtractReport> {
    extract_entries(
        archive,
        selected,
        into,
        &ExtractOptions::default(),
        &CancelToken::new(),
        &mut |_| {},
    )
}

const NAMES: [&str; 4] = ["top.txt", "a/b/c.txt", "a/b/d/e.txt", "a/f.txt"];

#[test]
fn folders_are_listed_even_when_only_implied() {
    let temp = tempdir().unwrap();
    let archive = temp.path().join("x.zip");
    zip_of(&archive, &NAMES);
    let names = |folder| -> Vec<(String, bool)> {
        list_folder(&archive, folder, None, None)
            .unwrap()
            .into_iter()
            .map(|c| (c.path, c.is_dir))
            .collect()
    };
    assert_eq!(names(""), [("a".into(), true), ("top.txt".into(), false)]);
    assert_eq!(
        names("a/"),
        [("a/b".into(), true), ("a/f.txt".into(), false)]
    );
    assert!(list_folder(&archive, "nope", None, None).is_err());
    assert!(list_folder(&archive, "top.txt", None, None).is_err());
}

#[test]
fn selected_entries_arrive_under_their_own_names_without_overwriting() {
    let temp = tempdir().unwrap();
    let archive = temp.path().join("x.zip");
    zip_of(&archive, &NAMES);
    let out = temp.path().join("out");
    fs::create_dir(&out).unwrap();
    fs::write(out.join("f.txt"), "keep me").unwrap();

    let report = take(&archive, &["a/b", "a/f.txt"], &out).unwrap();
    assert_eq!(report.files.len(), 3);
    assert_eq!(fs::read_to_string(out.join("b/d/e.txt")).unwrap(), NAMES[2]);
    assert_eq!(fs::read_to_string(out.join("f.txt")).unwrap(), "keep me");
    assert_eq!(fs::read_to_string(out.join("f (2).txt")).unwrap(), NAMES[3]);
    assert!(!out.join("top.txt").exists() && !out.join("a").exists());

    assert!(take(&archive, &["missing"], &out).is_err());
    assert!(take(&archive, &[".."], &out).is_err());
    assert!(take(&archive, &[""], &out).is_err());
}

#[test]
fn solid_7z_skips_unselected_data_correctly() {
    let temp = tempdir().unwrap();
    let data = temp.path().join("data");
    fs::create_dir(&data).unwrap();
    for name in ["1.txt", "2.txt", "3.txt"] {
        fs::write(data.join(name), name.repeat(500)).unwrap();
    }
    let options = CompressOptions {
        format: WriteFormat::SevenZip,
        ..Default::default()
    };
    let cancel = CancelToken::new();
    let sources = [data.join("1.txt"), data.join("2.txt"), data.join("3.txt")];
    let archive = compress(&sources, temp.path(), "s", &options, &cancel, &mut |_| {})
        .unwrap()
        .archive;
    let out = temp.path().join("out");
    take(&archive, &["3.txt"], &out).unwrap();
    assert_eq!(
        fs::read_to_string(out.join("3.txt")).unwrap(),
        "3.txt".repeat(500)
    );
    assert_eq!(fs::read_dir(&out).unwrap().count(), 1);
}

#[test]
fn unsafe_selected_entries_are_rejected_before_writing() {
    let temp = tempdir().unwrap();
    let archive = temp.path().join("x.zip");
    zip_of(
        &archive,
        &["a/ok.txt", "a/../../evil.txt", "/a/abs.txt", "b.txt"],
    );
    let out = temp.path().join("out");
    // "/a/abs.txt" sits under "a" but is an absolute path.
    assert!(matches!(
        take(&archive, &["a"], &out),
        Err(Error::Unsafe { .. })
    ));
    assert!(!out.exists() && !temp.path().join("evil.txt").exists());
    // Entries outside the selection do not block it.
    take(&archive, &["b.txt"], &out).unwrap();
    assert!(out.join("b.txt").is_file());
}
