//! Local folders of cloud storage programs, found the way Files finds them.

mod registry;
mod sqlite;

use registry::{CLASSES_ROOT, CURRENT_USER, Key, LOCAL_MACHINE};
use serde_json::Value;
use std::collections::HashSet;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

/// The names match Files' `CloudProviders`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Provider {
    OneDrive,
    OneDriveCommercial,
    Mega,
    GoogleDrive,
    DropBox,
    AppleCloudDrive,
    AppleCloudPhotos,
    Nextcloud,
    Yandex,
    Box,
    Jottacloud,
    SynologyDrive,
    PCloud,
    AdobeCreativeCloud,
    Nutstore,
    Seadrive,
    Autodesk,
    OwnCloud,
    ProtonDrive,
    LucidLink,
    KDrive,
    SyncDrive,
    MagentaCloud,
    OXDrive,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloudDrive {
    pub provider: Provider,
    pub name: String,
    /// Not checked for existence: asking a virtual drive can block for many seconds.
    pub path: PathBuf,
    /// A file to take the icon from (`.ico`, `.exe` or `.dll`); else use the folder's icon.
    pub icon: Option<PathBuf>,
}

impl CloudDrive {
    fn new(provider: Provider, name: impl Into<String>, path: impl Into<PathBuf>) -> Self {
        Self {
            provider,
            name: name.into(),
            path: path.into(),
            icon: None,
        }
    }

    fn icon(mut self, icon: Option<PathBuf>) -> Self {
        self.icon = icon.filter(|path| path.is_file());
        self
    }
}

/// Every cloud folder of the current user. Reads the registry and some files of the sync
/// programs, so call it off the UI thread.
pub fn detect() -> Vec<CloudDrive> {
    let mut drives = Vec::new();
    one_drive(&mut drives);
    sharepoint(&mut drives);
    namespace(&mut drives);
    registry_providers(&mut drives);
    if let Some(local) = env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        dropbox(&local, &mut drives);
        box_drive(&local, &mut drives);
        ox_drive(&local, &mut drives);
        synology(&local, &mut drives);
        google_drive(&local, &mut drives);
    }
    tidy(drives)
}

/// One entry for each folder, the first find winning, in Files' order (provider, then name).
fn tidy(mut drives: Vec<CloudDrive>) -> Vec<CloudDrive> {
    let mut seen = HashSet::new();
    drives.retain(|drive| {
        let path = drive.path.to_string_lossy().to_lowercase();
        !path.is_empty() && seen.insert(path.trim_end_matches('\\').to_owned())
    });
    drives.sort_by_cached_key(|drive| (format!("{:?}", drive.provider), drive.name.clone()));
    drives
}

fn program_files(rest: &str) -> Option<PathBuf> {
    env::var_os("ProgramFiles").map(|root| PathBuf::from(root).join(rest))
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

const ONE_DRIVE_ACCOUNTS: &str = r"SOFTWARE\Microsoft\OneDrive\Accounts";

fn accounts() -> impl Iterator<Item = Key> {
    Key::open(CURRENT_USER, ONE_DRIVE_ACCOUNTS)
        .into_iter()
        .flat_map(|key| {
            key.subkeys()
                .into_iter()
                .filter_map(move |name| key.child(&name))
        })
}

fn one_drive(drives: &mut Vec<CloudDrive>) {
    for account in accounts() {
        let Some(folder) = account.string("UserFolder") else {
            continue;
        };
        let name = match account.string("DisplayName") {
            Some(display) if !display.trim().is_empty() => format!("OneDrive - {display}"),
            _ => "OneDrive".to_owned(),
        };
        if drives.iter().all(|drive| drive.name != name) {
            drives.push(
                CloudDrive::new(Provider::OneDrive, name, folder)
                    .icon(program_files(r"Microsoft OneDrive\OneDrive.exe")),
            );
        }
    }
}

/// SharePoint libraries are mounted side by side; their common parent is the drive.
fn sharepoint(drives: &mut Vec<CloudDrive>) {
    for account in accounts() {
        let own = account.string("UserFolder").unwrap_or_default();
        let Some(mounts) = account.child("ScopeIdToMountPointPathCache") else {
            continue;
        };
        let mut parents: Vec<PathBuf> = mounts
            .value_names()
            .iter()
            .filter_map(|name| mounts.string(name))
            .filter(|mount| mount.to_lowercase() != own.to_lowercase())
            .filter_map(|mount| Path::new(&mount).parent().map(Path::to_owned))
            .collect();
        parents.sort();
        for parent in parents {
            let name = format!("SharePoint - {}", file_name(&parent));
            if drives
                .iter()
                .all(|drive| drive.name.to_lowercase() != name.to_lowercase())
            {
                drives.push(CloudDrive::new(Provider::OneDriveCommercial, name, parent));
            }
        }
    }
}

/// Folders pinned to Explorer's navigation pane.
fn namespace(drives: &mut Vec<CloudDrive>) {
    let Some(pinned) = Key::open(
        CURRENT_USER,
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\Desktop\NameSpace",
    ) else {
        return;
    };
    let sync_roots = Key::open(LOCAL_MACHINE, SYNC_ROOTS);
    for id in pinned.subkeys() {
        let Some(class) = Key::open(CLASSES_ROOT, &format!(r"CLSID\{id}")) else {
            continue;
        };
        if class.number("System.IsPinnedToNameSpaceTree") != Some(1) {
            continue;
        }
        let Some(entry) = pinned.child(&id) else {
            continue;
        };
        let Some(identifier) = entry.string("") else {
            continue;
        };
        let Some(folder) = class
            .child(r"Instance\InitPropertyBag")
            .and_then(|bag| bag.string("TargetFolderPath"))
        else {
            continue;
        };
        let application = entry.string("ApplicationName");
        let registered = sync_roots
            .as_ref()
            .and_then(|roots| roots.child(&identifier))
            .and_then(|root| root.string(""));
        let Some(provider) = classify(&identifier, application.as_deref(), registered.as_deref())
        else {
            continue;
        };
        let title = class.string("");
        let name = namespace_name(provider, &folder, &identifier, title.as_deref());
        let icon = class
            .child("DefaultIcon")
            .and_then(|key| key.string(""))
            .map(|value| icon_file(&value));
        drives.push(CloudDrive::new(provider, name, folder).icon(icon));
    }
}

/// `DefaultIcon` values may carry an index and quotes: `"C:\x.exe",0`.
fn icon_file(value: &str) -> PathBuf {
    let file = match value.rsplit_once(',') {
        Some((file, index)) if index.trim().parse::<i32>().is_ok() => file,
        _ => value,
    };
    PathBuf::from(file.trim().trim_matches('"'))
}

fn classify(
    identifier: &str,
    application: Option<&str>,
    registered: Option<&str>,
) -> Option<Provider> {
    for (prefix, provider) in [
        ("iCloudDrive", Provider::AppleCloudDrive),
        ("iCloudPhotos", Provider::AppleCloudPhotos),
        ("ownCloud", Provider::OwnCloud),
        ("ProtonDrive", Provider::ProtonDrive),
        ("SyncCom", Provider::SyncDrive),
    ] {
        if identifier.starts_with(prefix) {
            return Some(provider);
        }
    }
    if application == Some("Nextcloud") {
        return Some(Provider::Nextcloud);
    }
    if application == Some("kDrive") || registered == Some("kDrive") {
        return Some(Provider::KDrive);
    }
    Some(match identifier {
        "MEGA" => Provider::Mega,
        "Nextcloud" => Provider::Nextcloud,
        "Jottacloud" => Provider::Jottacloud,
        "Creative Cloud Files" => Provider::AdobeCreativeCloud,
        "kDrive" => Provider::KDrive,
        "Lucid" => Provider::LucidLink,
        "MagentaCLOUD" => Provider::MagentaCloud,
        _ => return None,
    })
}

fn namespace_name(
    provider: Provider,
    folder: &str,
    identifier: &str,
    title: Option<&str>,
) -> String {
    let titled = |fallback: &str| {
        title
            .filter(|title| !title.is_empty())
            .unwrap_or(fallback)
            .to_owned()
    };
    match provider {
        Provider::Mega => format!("MEGA ({})", file_name(Path::new(folder))),
        Provider::Nextcloud if !identifier.is_empty() => identifier.to_owned(),
        Provider::Nextcloud => "Nextcloud".to_owned(),
        Provider::Jottacloud => "Jottacloud".to_owned(),
        Provider::AppleCloudDrive => "iCloud Drive".to_owned(),
        Provider::AppleCloudPhotos => "iCloud Photos".to_owned(),
        Provider::AdobeCreativeCloud => "Creative Cloud Files".to_owned(),
        Provider::ProtonDrive => "Proton Drive".to_owned(),
        Provider::OwnCloud => titled("ownCloud"),
        Provider::KDrive => titled("kDrive"),
        Provider::LucidLink => titled("lucidLink"),
        Provider::SyncDrive => titled("Sync"),
        Provider::MagentaCloud => titled("MagentaCLOUD"),
        _ => titled("Cloud"),
    }
}

const SYNC_ROOTS: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\SyncRootManager";

/// Programs that record their folder in the registry.
fn registry_providers(drives: &mut Vec<CloudDrive>) {
    let value = |path: &str, name: &str| Key::open(CURRENT_USER, path)?.string(name);
    if let Some(folder) = value(r"SOFTWARE\Yandex\Yandex.Disk.2", "RootFolder") {
        drives.push(CloudDrive::new(Provider::Yandex, "Yandex Disk", folder));
    }
    if let Some(folder) = value(r"SOFTWARE\pCloud", "SyncDrive") {
        drives.push(
            CloudDrive::new(Provider::PCloud, "pCloud Drive", folder)
                .icon(program_files(r"pCloud Drive\pCloud.exe")),
        );
    }
    if let Some(folder) = value(
        r"Software\SeaDrive\Seafile Drive Client\Settings",
        "seadriveRoot",
    ) {
        drives.push(
            CloudDrive::new(Provider::Seadrive, "Seadrive", folder)
                .icon(program_files(r"SeaDrive\bin\seadrive.exe")),
        );
    }
    nutstore(drives);
    autodesk(drives);
}

fn nutstore(drives: &mut Vec<CloudDrive>) {
    if Key::open(CURRENT_USER, r"SOFTWARE\Nutstore").is_none() {
        return;
    }
    let Some(roots) = Key::open(LOCAL_MACHINE, SYNC_ROOTS) else {
        return;
    };
    for id in roots.subkeys() {
        if !id.starts_with("Nutstore-") {
            continue;
        }
        // The id is `provider!user SID!account`.
        let folder = id
            .split('!')
            .nth(1)
            .and_then(|sid| roots.child(&format!(r"{id}\UserSyncRoots"))?.string(sid));
        if let Some(folder) = folder {
            drives.push(
                CloudDrive::new(Provider::Nutstore, "Nutstore", folder)
                    .icon(program_files(r"Nutstore\Nutstore.exe")),
            );
        }
    }
}

fn autodesk(drives: &mut Vec<CloudDrive>) {
    if Key::open(LOCAL_MACHINE, r"Software\Autodesk\Desktop Connector").is_none() {
        return;
    }
    let Some(profile) = env::var_os("USERPROFILE") else {
        return;
    };
    let folders = fs::read_dir(PathBuf::from(profile).join("DC"));
    for entry in folders.into_iter().flatten().flatten() {
        if entry.path().is_dir() {
            let name = format!("Autodesk - {}", entry.file_name().to_string_lossy());
            drives.push(
                CloudDrive::new(Provider::Autodesk, name, entry.path()).icon(program_files(
                    r"Autodesk\Desktop Connector\DesktopConnector.Applications.Tray.exe",
                )),
            );
        }
    }
}

fn json(path: &Path) -> Option<Value> {
    let text = fs::read_to_string(path).ok()?;
    serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()
}

fn dropbox(local: &Path, drives: &mut Vec<CloudDrive>) {
    let mut info = local.join(r"Dropbox\info.json");
    if !info.is_file() {
        // The Store version keeps it in its package; take the newest.
        let packages = fs::read_dir(local.join("Packages"));
        let newest = packages
            .into_iter()
            .flatten()
            .flatten()
            .filter(|entry| {
                let name = entry.file_name();
                name.to_string_lossy().starts_with("DropboxInc.Dropbox_")
            })
            .filter_map(|entry| {
                let file = entry.path().join(r"LocalCache\Local\Dropbox\info.json");
                Some((file.metadata().ok()?.modified().ok()?, file))
            })
            .max();
        let Some((_, file)) = newest else {
            return;
        };
        info = file;
    }
    let Some(info) = json(&info) else {
        return;
    };
    for (account, name) in [("personal", "Dropbox"), ("business", "Dropbox Business")] {
        if let Some(folder) = info[account]["path"].as_str() {
            drives.push(CloudDrive::new(Provider::DropBox, name, folder));
        }
    }
}

fn box_drive(local: &Path, drives: &mut Vec<CloudDrive>) {
    let folder = [
        r"Box\Box\data\shell\sync_root_folder.txt",
        r"Box Sync\sync_root_folder.txt",
    ]
    .iter()
    .find_map(|file| fs::read_to_string(local.join(file)).ok());
    if let Some(folder) = folder {
        let folder = folder.trim_start_matches('\u{feff}').trim();
        drives.push(CloudDrive::new(Provider::Box, "Box", folder));
    }
}

fn ox_drive(local: &Path, drives: &mut Vec<CloudDrive>) {
    let Some(config) = json(&local.join(r"Open-Xchange\OXDrive\userConfig.json")) else {
        return;
    };
    let Some(folder) = config["Accounts"][0]["MainFolderPath"].as_str() else {
        return;
    };
    let install = Key::open(LOCAL_MACHINE, r"SOFTWARE\WOW6432Node\Open-Xchange\OXDrive")
        .and_then(|key| key.string("InstallDir"))
        .map(PathBuf::from)
        .or_else(|| {
            env::var_os("ProgramFiles(x86)")
                .map(|root| PathBuf::from(root).join(r"Open-Xchange\OXDrive"))
        });
    drives.push(
        CloudDrive::new(Provider::OXDrive, "OX Drive", folder)
            .icon(install.map(|dir| dir.join("OXDrive.exe"))),
    );
}

fn synology(local: &Path, drives: &mut Vec<CloudDrive>) {
    let Some(database) = sqlite::Database::open(&local.join(r"SynologyDrive\data\db\sys.sqlite"))
    else {
        return;
    };
    let connections = database.rows("SELECT id, conn_type, host_name FROM connection_table");
    for session in database.rows("SELECT conn_id, sync_folder FROM session_table") {
        let [connection, Some(folder)] = session.as_slice() else {
            continue;
        };
        // Type 1 is a sync task; 2 is a backup.
        let host = connections.iter().find_map(|row| match row.as_slice() {
            [id, Some(kind), host] if id == connection && kind == "1" => Some(host),
            _ => None,
        });
        if let Some(host) = host
            && !folder.trim().is_empty()
        {
            let name = format!(
                "Synology Drive - {} ({})",
                host.as_deref().unwrap_or_default(),
                file_name(Path::new(folder))
            );
            drives.push(CloudDrive::new(Provider::SynologyDrive, name, folder));
        }
    }
}

fn google_drive_installed() -> bool {
    ["ProgramFiles", "ProgramFiles(x86)"]
        .iter()
        .filter_map(env::var_os)
        .any(|root| {
            let folder = PathBuf::from(root).join(r"Google\Drive File Stream");
            // The program sits in a folder named after its version. Uninstalling can leave
            // helpers behind, so look for the program itself.
            fs::read_dir(folder)
                .into_iter()
                .flatten()
                .flatten()
                .any(|version| version.path().join("GoogleDriveFS.exe").is_file())
        })
}

fn google_drive(local: &Path, drives: &mut Vec<CloudDrive>) {
    // Its settings stay after uninstalling.
    if !google_drive_installed() {
        return;
    }
    let preferences = Key::open(CURRENT_USER, r"Software\Google\DriveFS")
        .and_then(|key| key.string("PerAccountPreferences"));
    google_drive_from(local, preferences.as_deref(), drives);
}

fn google_drive_from(local: &Path, preferences: Option<&str>, drives: &mut Vec<CloudDrive>) {
    let icon = program_files(r"Google\Drive File Stream\drive_fs.ico");
    let database = sqlite::Database::open(&local.join(r"Google\DriveFS\root_preference_sqlite.db"));
    if let Some(database) = database {
        // Mirrored folders.
        for row in database.rows("SELECT title, last_seen_absolute_path FROM roots") {
            let [title, Some(path)] = row.as_slice() else {
                continue;
            };
            let path = path.strip_prefix(r"\\?\").unwrap_or(path);
            if !path.trim().is_empty() {
                let title = title.clone().unwrap_or_else(|| file_name(Path::new(path)));
                let name = format!("Google Drive ({title})");
                drives.push(CloudDrive::new(Provider::GoogleDrive, name, path));
            }
        }
        // Streamed drives.
        for row in database.rows("SELECT name, last_mount_point FROM media WHERE fs_type=10") {
            let [name, Some(mount)] = row.as_slice() else {
                continue;
            };
            if !mount.trim().is_empty() {
                let path = drive_root(mount).join("My Drive");
                let name = name.clone().unwrap_or_else(|| "My Drive".to_owned());
                drives.push(CloudDrive::new(Provider::GoogleDrive, name, path).icon(icon.clone()));
            }
        }
    }
    if let Some(mount) = preferences.and_then(mount_point) {
        let path = drive_root(&mount).join("My Drive");
        drives.push(CloudDrive::new(Provider::GoogleDrive, "Google Drive", path).icon(icon));
    }
}

/// The mount point of the first account in `PerAccountPreferences`.
fn mount_point(preferences: &str) -> Option<String> {
    let value: Value = serde_json::from_str(preferences).ok()?;
    let first = value.as_object()?.values().next()?;
    let path = first[0]["value"]["mount_point_path"].as_str()?;
    (!path.is_empty()).then(|| path.to_owned())
}

/// A bare drive letter means its root.
fn drive_root(mount: &str) -> PathBuf {
    match mount.strip_suffix(':').unwrap_or(mount) {
        letter if letter.len() == 1 => PathBuf::from(format!(r"{letter}:\")),
        _ => PathBuf::from(mount),
    }
}

#[cfg(test)]
mod tests;
