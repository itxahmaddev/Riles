use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

use riles_archive::*;
use tempfile::{TempDir, tempdir};
use zip::write::SimpleFileOptions;

const FORMATS: [WriteFormat; 2] = [WriteFormat::Zip, WriteFormat::SevenZip];

fn put(path: &Path, content: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap()
}

fn pack(sources: &[PathBuf], folder: &Path, options: &CompressOptions) -> CompressReport {
    compress(
        sources,
        folder,
        "out",
        options,
        &CancelToken::new(),
        &mut |_| {},
    )
    .unwrap()
}

fn unpack(archive: &Path, into: &Path, options: &ExtractOptions) -> Result<ExtractReport> {
    extract(archive, into, options, &CancelToken::new(), &mut |_| {})
}

fn password(text: &str) -> ExtractOptions {
    ExtractOptions {
        password: Some(text.into()),
        ..Default::default()
    }
}

/// A folder "data" with a file, a nested file, an empty file and an empty folder.
fn sample() -> (TempDir, PathBuf) {
    let temp = tempdir().unwrap();
    let data = temp.path().join("data");
    put(&data.join("a.txt"), &b"alpha ".repeat(1000));
    put(&data.join("sub/b.txt"), b"beta");
    put(&data.join("empty.txt"), b"");
    fs::create_dir(data.join("hollow")).unwrap();
    (temp, data)
}

fn zip_of(path: &Path, names: &[&str]) {
    let mut writer = zip::ZipWriter::new(File::create(path).unwrap());
    for name in names {
        writer
            .start_file(*name, SimpleFileOptions::default())
            .unwrap();
        writer.write_all(b"new").unwrap();
    }
    writer.finish().unwrap();
}

fn seven_of(path: &Path, names: &[&str]) {
    let mut writer = sevenz_rust2::ArchiveWriter::new(File::create(path).unwrap()).unwrap();
    for name in names {
        writer
            .push_archive_entry(
                sevenz_rust2::ArchiveEntry::new_file(name),
                Some(&b"new"[..]),
            )
            .unwrap();
    }
    writer.finish().unwrap();
}

/// Writes the name straight into the header, bypassing the builder's own checks.
fn tar_header(name: &str, kind: tar::EntryType, link: &str, size: u64) -> tar::Header {
    let mut header = tar::Header::new_gnu();
    header.as_old_mut().name[..name.len()].copy_from_slice(name.as_bytes());
    header.as_old_mut().linkname[..link.len()].copy_from_slice(link.as_bytes());
    header.set_entry_type(kind);
    header.set_size(size);
    header.set_mode(0o644);
    header.set_cksum();
    header
}

fn tar_of(path: &Path, entries: &[(&str, tar::EntryType, &str)]) {
    let mut builder = tar::Builder::new(File::create(path).unwrap());
    for (name, kind, link) in entries {
        let data: &[u8] = if kind.is_file() { b"new" } else { b"" };
        builder
            .append(&tar_header(name, *kind, link, data.len() as u64), data)
            .unwrap();
    }
    builder.finish().unwrap();
}

#[test]
fn round_trip_with_progress() {
    for format in FORMATS {
        for level in [Level::None, Level::Normal] {
            let (temp, data) = sample();
            let options = CompressOptions {
                format,
                level,
                ..Default::default()
            };
            let report = pack(std::slice::from_ref(&data), temp.path(), &options);

            let names: Vec<_> = list(&report.archive, None, None)
                .unwrap()
                .into_iter()
                .map(|e| e.name.trim_end_matches('/').to_owned())
                .collect();
            for name in ["a.txt", "sub/b.txt", "empty.txt", "hollow"] {
                assert!(names.iter().any(|n| n == name), "{format:?} {names:?}");
            }

            let out = temp.path().join("x");
            let mut last = Progress::default();
            let done = extract(
                &report.archive,
                &out,
                &ExtractOptions::default(),
                &CancelToken::new(),
                &mut |p| last = p.clone(),
            )
            .unwrap();
            assert_eq!(done.files.len(), 3);
            assert_eq!(read(&out.join("sub/b.txt")), "beta");
            assert_eq!(read(&out.join("a.txt")), "alpha ".repeat(1000));
            assert!(out.join("hollow").is_dir());
            assert_eq!(
                (last.processed_items, last.processed_bytes),
                (last.total_items, last.total_bytes)
            );
        }
    }
}

#[test]
fn several_sources_keep_their_names_and_taken_names_are_numbered() {
    let (temp, data) = sample();
    put(&temp.path().join("loose.txt"), b"loose");
    put(&temp.path().join("out.zip"), b"keep me");
    let sources = [data, temp.path().join("loose.txt")];
    let report = pack(&sources, temp.path(), &CompressOptions::default());
    assert_eq!(report.archive, temp.path().join("out (2).zip"));
    assert_eq!(read(&temp.path().join("out.zip")), "keep me");

    let out = temp.path().join("x");
    unpack(&report.archive, &out, &ExtractOptions::default()).unwrap();
    assert_eq!(read(&out.join("data/sub/b.txt")), "beta");
    assert_eq!(read(&out.join("loose.txt")), "loose");
}

#[test]
fn folder_without_files_keeps_its_name() {
    let temp = tempdir().unwrap();
    fs::create_dir_all(temp.path().join("shell/inner")).unwrap();
    for format in FORMATS {
        let options = CompressOptions {
            format,
            ..Default::default()
        };
        let report = pack(&[temp.path().join("shell")], temp.path(), &options);
        let out = tempdir().unwrap();
        unpack(&report.archive, out.path(), &ExtractOptions::default()).unwrap();
        assert!(out.path().join("shell/inner").is_dir());
    }
}

#[test]
fn passwords() {
    for format in FORMATS {
        let (temp, data) = sample();
        let options = CompressOptions {
            format,
            password: Some("secret".into()),
            ..Default::default()
        };
        let archive = pack(&[data], temp.path(), &options).archive;
        assert!(is_encrypted(&archive).unwrap());

        let out = temp.path().join("x");
        let missing = unpack(&archive, &out, &ExtractOptions::default());
        assert!(
            matches!(missing, Err(Error::PasswordRequired)),
            "{format:?} {missing:?}"
        );
        let wrong = unpack(&archive, &out, &password("nope"));
        assert!(
            matches!(wrong, Err(Error::WrongPassword)),
            "{format:?} {wrong:?}"
        );
        assert!(!out.join("a.txt").exists());

        unpack(&archive, &out, &password("secret")).unwrap();
        assert_eq!(read(&out.join("sub/b.txt")), "beta");
    }
}

#[test]
fn cancelling_removes_the_partial_archive() {
    for format in FORMATS {
        let (temp, data) = sample();
        let cancel = CancelToken::new();
        let stop = cancel.clone();
        let options = CompressOptions {
            format,
            ..Default::default()
        };
        let result = compress(
            std::slice::from_ref(&data),
            temp.path(),
            "out",
            &options,
            &cancel,
            &mut |p| {
                if !p.current.is_empty() {
                    stop.cancel();
                }
            },
        );
        assert!(matches!(result, Err(Error::Cancelled)), "{result:?}");
        assert!(
            !temp
                .path()
                .join(format!("out{}", format.extension()))
                .exists()
        );
        assert!(!is_compression_in_progress(
            &temp.path().join(format!("out{}", format.extension()))
        ));
    }
}

#[test]
fn cancelling_extraction_leaves_no_half_file() {
    for format in FORMATS {
        let (temp, data) = sample();
        let options = CompressOptions {
            format,
            ..Default::default()
        };
        let archive = pack(&[data], temp.path(), &options).archive;
        let cancel = CancelToken::new();
        let stop = cancel.clone();
        let out = temp.path().join("x");
        let result = extract(
            &archive,
            &out,
            &ExtractOptions::default(),
            &cancel,
            &mut |p| {
                if !p.current.is_empty() {
                    stop.cancel();
                }
            },
        );
        assert!(matches!(result, Err(Error::Cancelled)), "{result:?}");
        assert!(!out.join("a.txt").exists());
    }
}

#[test]
fn existing_files_are_never_overwritten() {
    let temp = tempdir().unwrap();
    let archive = temp.path().join("a.zip");
    zip_of(&archive, &["f.txt"]);
    let out = temp.path().join("x");
    put(&out.join("f.txt"), b"old");

    let renamed = unpack(&archive, &out, &ExtractOptions::default()).unwrap();
    assert_eq!(renamed.files, [out.join("f (2).txt")]);

    let mut options = ExtractOptions {
        conflict: Conflict::Skip,
        ..Default::default()
    };
    assert_eq!(unpack(&archive, &out, &options).unwrap().skipped, ["f.txt"]);
    options.conflict = Conflict::Fail;
    assert!(matches!(
        unpack(&archive, &out, &options),
        Err(Error::Exists(_))
    ));
    assert_eq!(read(&out.join("f.txt")), "old");
}

#[test]
fn traversal_is_rejected_before_anything_is_written() {
    let bad = [
        "../evil.txt",
        "a/../../evil.txt",
        "/evil.txt",
        "..\\evil.txt",
        "C:/evil.txt",
        ".. /evil.txt",
    ];
    for name in bad {
        let temp = tempdir().unwrap();
        let zip = temp.path().join("a.zip");
        let seven = temp.path().join("a.7z");
        let tar = temp.path().join("a.tar");
        zip_of(&zip, &["good.txt", name]);
        seven_of(&seven, &["good.txt", name]);
        tar_of(
            &tar,
            &[
                ("good.txt", tar::EntryType::Regular, ""),
                (name, tar::EntryType::Regular, ""),
            ],
        );
        for archive in [zip, seven, tar] {
            let out = temp.path().join("deep/out");
            let result = unpack(&archive, &out, &ExtractOptions::default());
            assert!(
                matches!(result, Err(Error::Unsafe { .. })),
                "{name} {archive:?} {result:?}"
            );
            assert!(!out.join("good.txt").exists());
            assert!(!temp.path().join("evil.txt").exists());
            assert!(!temp.path().join("deep/evil.txt").exists());
        }
    }
}

#[test]
fn links_in_archives() {
    use tar::EntryType::{Link, Regular, Symlink};
    let temp = tempdir().unwrap();
    let archive = temp.path().join("a.tar");
    for (kind, target) in [
        (Symlink, "../outside"),
        (Symlink, "sub/../../outside"),
        (Symlink, "/etc/passwd"),
        (Symlink, "C:\\Windows"),
        (Link, "../outside"),
    ] {
        tar_of(&archive, &[("link", kind, target)]);
        let result = unpack(&archive, &temp.path().join("x"), &ExtractOptions::default());
        assert!(
            matches!(result, Err(Error::Unsafe { .. })),
            "{target} {result:?}"
        );
    }

    // A link staying inside is skipped, never created.
    tar_of(
        &archive,
        &[
            ("real.txt", Regular, ""),
            ("sub/link", Symlink, "../real.txt"),
        ],
    );
    let out = temp.path().join("y");
    let report = unpack(&archive, &out, &ExtractOptions::default()).unwrap();
    assert_eq!(report.skipped, ["sub/link"]);
    assert!(out.join("sub/link").symlink_metadata().is_err());

    let zip = temp.path().join("a.zip");
    let mut writer = zip::ZipWriter::new(File::create(&zip).unwrap());
    writer
        .add_symlink("link", "../outside", SimpleFileOptions::default())
        .unwrap();
    writer.finish().unwrap();
    let result = unpack(&zip, &temp.path().join("z"), &ExtractOptions::default());
    assert!(matches!(result, Err(Error::Unsafe { .. })), "{result:?}");
}

fn link_dir(target: &Path, link: &Path) {
    #[cfg(windows)]
    {
        // A junction needs no privileges.
        let status = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .output()
            .unwrap();
        assert!(status.status.success(), "{status:?}");
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).unwrap();
}

#[test]
fn existing_links_in_the_destination_are_not_followed() {
    let temp = tempdir().unwrap();
    let outside = temp.path().join("outside");
    let out = temp.path().join("out");
    fs::create_dir_all(&outside).unwrap();
    fs::create_dir_all(&out).unwrap();
    link_dir(&outside, &out.join("jump"));

    let archive = temp.path().join("a.zip");
    zip_of(&archive, &["jump/evil.txt"]);
    let result = unpack(&archive, &out, &ExtractOptions::default());
    assert!(matches!(result, Err(Error::Unsafe { .. })), "{result:?}");
    assert!(!outside.join("evil.txt").exists());

    // Compressing does not follow them either.
    put(&outside.join("private.txt"), b"private");
    put(&out.join("ok.txt"), b"ok");
    let options = CompressOptions {
        unreadable: Unreadable::Skip,
        ..Default::default()
    };
    let report = pack(std::slice::from_ref(&out), temp.path(), &options);
    assert_eq!(report.skipped, [out.join("jump")]);
    assert_eq!(list(&report.archive, None, None).unwrap().len(), 1);
    assert!(matches!(
        compress(
            &[out],
            temp.path(),
            "strict",
            &CompressOptions::default(),
            &CancelToken::new(),
            &mut |_| {}
        ),
        Err(Error::Unreadable(_))
    ));
}

#[test]
fn extract_here_modes() {
    let temp = tempdir().unwrap();
    let here = temp.path();
    let many = here.join("many.zip");
    let one = here.join("one.zip");
    zip_of(&many, &["a.txt", "b.txt"]);
    zip_of(&one, &["root/a.txt", "root/b.txt"]);
    let run = |archive: &Path, mode| {
        extract_here(
            archive,
            here,
            mode,
            &ExtractOptions::default(),
            &CancelToken::new(),
            &mut |_| {},
        )
        .unwrap()
        .destination
    };

    assert_eq!(run(&one, ExtractHere::Smart), here);
    assert!(here.join("root/a.txt").exists());
    assert_eq!(run(&many, ExtractHere::Smart), here.join("many"));
    assert_eq!(run(&many, ExtractHere::Smart), here.join("many (2)"));
    assert_eq!(run(&one, ExtractHere::ChildFolder), here.join("one"));
    assert_eq!(run(&many, ExtractHere::Here), here);
    assert!(here.join("a.txt").exists());
}

#[test]
fn tar_gz_and_gz() {
    let temp = tempdir().unwrap();
    let tar_path = temp.path().join("a.tar");
    tar_of(&tar_path, &[("dir/f.txt", tar::EntryType::Regular, "")]);

    let gzip = |to: &Path, data: &[u8]| {
        let mut encoder =
            flate2::write::GzEncoder::new(File::create(to).unwrap(), Default::default());
        encoder.write_all(data).unwrap();
        encoder.finish().unwrap();
    };
    let tgz = temp.path().join("b.tar.gz");
    gzip(&tgz, &fs::read(&tar_path).unwrap());
    let out = temp.path().join("x");
    unpack(&tgz, &out, &ExtractOptions::default()).unwrap();
    assert_eq!(read(&out.join("dir/f.txt")), "new");

    // No stored name: the archive's name without ".gz".
    let gz = temp.path().join("notes.txt.gz");
    gzip(&gz, b"hello");
    assert_eq!(list(&gz, None, None).unwrap()[0].name, "notes.txt");
    unpack(&gz, &out, &ExtractOptions::default()).unwrap();
    assert_eq!(read(&out.join("notes.txt")), "hello");
}

#[test]
fn selection_rules() {
    assert!(can_decompress(&["a.ZIP", "b.tar.gz"]));
    assert!(!can_decompress(&["a.zip", "b.txt"]));
    assert!(!can_compress(&["a.7z"]));
    assert!(can_compress(&["a.7z", "b.7z"]));
    assert_eq!(archive_name_for(&["x/photo.jpg"]), "photo.jpg");
    assert_eq!(archive_name_for(&["x/a", "x/b"]), "x");
    assert_eq!(child_folder_name(Path::new("p/name.tar.gz")), "name");
}
