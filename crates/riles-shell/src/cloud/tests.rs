use super::*;

fn write(root: &Path, file: &str, text: &str) {
    let path = root.join(file);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn database(root: &Path, file: &str, statements: &[&str]) {
    let path = root.join(file);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let database = sqlite::Database::create(&path).unwrap();
    for statement in statements {
        database.rows(statement);
    }
}

fn found(drives: &[CloudDrive]) -> Vec<(&str, &str)> {
    drives
        .iter()
        .map(|d| (d.name.as_str(), d.path.to_str().unwrap()))
        .collect()
}

#[test]
fn settings_files() {
    let local = tempfile::tempdir().unwrap();
    let root = local.path();
    write(
        root,
        r"Packages\DropboxInc.Dropbox_x\LocalCache\Local\Dropbox\info.json",
        r#"{"personal":{"path":"C:\\Dropbox"},"business":{"path":"C:\\Work"}}"#,
    );
    write(root, r"Box Sync\sync_root_folder.txt", "C:\\Box\r\n");
    write(
        root,
        r"Open-Xchange\OXDrive\userConfig.json",
        r#"{"Accounts":[{"MainFolderPath":"C:\\OX"}]}"#,
    );
    let mut drives = Vec::new();
    dropbox(root, &mut drives);
    box_drive(root, &mut drives);
    ox_drive(root, &mut drives);
    assert_eq!(
        found(&drives),
        [
            ("Dropbox", r"C:\Dropbox"),
            ("Dropbox Business", r"C:\Work"),
            ("Box", r"C:\Box"),
            ("OX Drive", r"C:\OX"),
        ]
    );
}

#[test]
fn synology_sync_tasks_only() {
    let local = tempfile::tempdir().unwrap();
    database(
        local.path(),
        r"SynologyDrive\data\db\sys.sqlite",
        &[
            "CREATE TABLE connection_table (id INTEGER, conn_type INTEGER, host_name TEXT)",
            "CREATE TABLE session_table (conn_id INTEGER, sync_folder TEXT)",
            "INSERT INTO connection_table VALUES (1, 1, 'nas'), (2, 2, 'backup')",
            r"INSERT INTO session_table VALUES (1, 'C:\Sync\Team\'), (2, 'C:\Backup')",
        ],
    );
    let mut drives = Vec::new();
    synology(local.path(), &mut drives);
    assert_eq!(
        found(&drives),
        [("Synology Drive - nas (Team)", r"C:\Sync\Team\")]
    );
}

#[test]
fn google_drive_mirrors_mounts_and_fallback() {
    let local = tempfile::tempdir().unwrap();
    database(
        local.path(),
        r"Google\DriveFS\root_preference_sqlite.db",
        &[
            "CREATE TABLE roots (title TEXT, last_seen_absolute_path TEXT)",
            "CREATE TABLE media (name TEXT, last_mount_point TEXT, fs_type INTEGER)",
            r"INSERT INTO roots VALUES ('Docs', '\\?\C:\Docs')",
            "INSERT INTO media VALUES ('Work', 'G', 10), ('Stick', 'E', 1)",
        ],
    );
    let preferences = r#"{"1":[{"value":{"mount_point_path":"G"}}]}"#;
    let mut drives = Vec::new();
    google_drive_from(local.path(), Some(preferences), &mut drives);
    assert_eq!(
        found(&tidy(drives)),
        [
            ("Google Drive (Docs)", r"C:\Docs"),
            ("Work", r"G:\My Drive"),
        ]
    );
}

#[test]
fn navigation_pane_entries() {
    assert_eq!(
        classify("iCloudDrive!x", None, None),
        Some(Provider::AppleCloudDrive)
    );
    assert_eq!(
        classify("abc", Some("Nextcloud"), None),
        Some(Provider::Nextcloud)
    );
    assert_eq!(
        classify("abc", None, Some("kDrive")),
        Some(Provider::KDrive)
    );
    assert_eq!(classify("OneDrive", None, None), None);
    assert_eq!(
        namespace_name(Provider::Mega, r"C:\me\Cloud\", "MEGA", None),
        "MEGA (Cloud)"
    );
    assert_eq!(
        namespace_name(Provider::KDrive, "", "x", Some("")),
        "kDrive"
    );
    assert_eq!(
        icon_file(r#""C:\a, b\x.exe",-3"#),
        Path::new(r"C:\a, b\x.exe")
    );
    assert_eq!(drive_root("G:"), Path::new(r"G:\"));
}

#[test]
fn live_detection_is_sorted_and_unique() {
    let drives = detect();
    assert_eq!(tidy(drives.clone()), drives);
}
