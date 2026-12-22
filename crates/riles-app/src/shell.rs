//! What Windows knows: file icons and thumbnails, drives and WSL distributions.

use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};
use riles_core::Entry;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

#[derive(Clone, Debug)]
pub struct Drive {
    pub path: PathBuf,
    pub label: String,
    pub total: u64,
    pub free: u64,
    pub network: bool,
}

/// Which picture: files of one type share theirs, everything else has its own.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Key {
    path: Option<PathBuf>,
    extension: String,
    pixels: u32,
}

struct Request {
    key: Key,
    path: PathBuf,
}

/// Shell icons, loaded on a background thread and kept as textures.
pub struct IconStore {
    requests: Sender<Request>,
    replies: Receiver<(Key, Option<ColorImage>)>,
    /// `None` while loading, and for items Windows has no picture for.
    textures: RefCell<HashMap<Key, Option<TextureHandle>>>,
}

const MAX_CACHED: usize = 3_000;
/// Types whose picture depends on the file, not only on the type.
const OWN_PICTURE: &[&str] = &[
    "exe", "lnk", "ico", "url", "png", "jpg", "jpeg", "gif", "bmp", "webp", "tif", "tiff", "heic",
    "mp4", "mkv", "mov", "avi", "webm", "pdf",
];

impl IconStore {
    pub fn new(ctx: egui::Context) -> Self {
        let (requests, queue) = mpsc::channel::<Request>();
        let (answers, replies) = mpsc::channel();
        thread::spawn(move || {
            system::initialize_com();
            for request in queue {
                let image = system::picture(&request.path, request.key.pixels);
                if answers.send((request.key, image)).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        });
        Self {
            requests,
            replies,
            textures: RefCell::default(),
        }
    }

    pub fn poll(&self, ctx: &egui::Context) {
        while let Ok((key, image)) = self.replies.try_recv() {
            let texture = image.map(|i| ctx.load_texture("shell", i, TextureOptions::LINEAR));
            self.textures.borrow_mut().insert(key, texture);
        }
    }

    /// The picture for `entry`, asking for it the first time.
    pub fn get(&self, entry: &Entry, pixels: u32) -> Option<TextureHandle> {
        let extension = entry.extension().to_ascii_lowercase();
        let own = entry.is_dir || OWN_PICTURE.contains(&extension.as_str());
        self.request(
            Key {
                path: own.then(|| entry.path.clone()),
                extension,
                pixels,
            },
            &entry.path,
        )
    }

    pub fn for_path(&self, path: &Path, pixels: u32) -> Option<TextureHandle> {
        self.request(
            Key {
                path: Some(path.to_path_buf()),
                extension: String::new(),
                pixels,
            },
            path,
        )
    }

    fn request(&self, key: Key, path: &Path) -> Option<TextureHandle> {
        let mut textures = self.textures.borrow_mut();
        if let Some(texture) = textures.get(&key) {
            return texture.clone();
        }
        if textures.len() >= MAX_CACHED {
            textures.clear();
        }
        textures.insert(key.clone(), None);
        let _ = self.requests.send(Request {
            key,
            path: path.to_path_buf(),
        });
        None
    }

    /// Forgets the pictures of single items, which may have changed on disk.
    pub fn refresh(&self) {
        self.textures
            .borrow_mut()
            .retain(|key, _| key.path.is_none());
    }
}

pub fn drives() -> Vec<Drive> {
    system::drives()
}

/// Names of the installed WSL distributions.
pub fn wsl_distributions() -> Vec<String> {
    system::wsl_distributions()
}

#[cfg(windows)]
mod system {
    use super::Drive;
    use eframe::egui::ColorImage;
    use std::os::windows::process::CommandExt;
    use std::path::{Path, PathBuf};
    use windows::Win32::Foundation::SIZE;
    use windows::Win32::Graphics::Gdi::{
        BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC,
        GetDIBits, GetObjectW, HBITMAP, ReleaseDC,
    };
    use windows::Win32::Storage::FileSystem::{
        GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
    };
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
    use windows::Win32::UI::Shell::{
        IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_RESIZETOFIT,
    };
    use windows::core::{HSTRING, PCWSTR};

    const DRIVE_REMOTE: u32 = 4;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    pub fn initialize_com() {
        // SAFETY: called once on a thread that only talks to the shell.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    }

    pub fn picture(path: &Path, pixels: u32) -> Option<ColorImage> {
        let name = HSTRING::from(path.as_os_str());
        let size = SIZE {
            cx: pixels as i32,
            cy: pixels as i32,
        };
        // SAFETY: `name` outlives the call, and the returned bitmap is deleted below.
        unsafe {
            let factory: IShellItemImageFactory = SHCreateItemFromParsingName(&name, None).ok()?;
            let bitmap = factory.GetImage(size, SIIGBF_RESIZETOFIT).ok()?;
            let image = read_bitmap(bitmap);
            let _ = DeleteObject(bitmap.into());
            image
        }
    }

    /// # Safety
    /// `bitmap` must be a valid bitmap handle.
    unsafe fn read_bitmap(bitmap: HBITMAP) -> Option<ColorImage> {
        let mut info = BITMAP::default();
        // SAFETY: `info` is as large as the size passed.
        let copied = unsafe {
            GetObjectW(
                bitmap.into(),
                size_of::<BITMAP>() as i32,
                Some((&raw mut info).cast()),
            )
        };
        let (width, height) = (info.bmWidth, info.bmHeight.abs());
        if copied == 0 || width <= 0 || height <= 0 || width > 2048 || height > 2048 {
            return None;
        }
        let mut header = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                // Negative: rows from the top down.
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels = vec![0u8; width as usize * height as usize * 4];
        // SAFETY: the buffer holds `height` rows of `width` 32-bit pixels, as the header says.
        let lines = unsafe {
            let screen = GetDC(None);
            let lines = GetDIBits(
                screen,
                bitmap,
                0,
                height as u32,
                Some(pixels.as_mut_ptr().cast()),
                &mut header,
                DIB_RGB_COLORS,
            );
            ReleaseDC(None, screen);
            lines
        };
        if lines == 0 {
            return None;
        }
        let opaque = pixels.as_chunks::<4>().0.iter().all(|p| p[3] == 0);
        for pixel in pixels.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
            if opaque {
                pixel[3] = 255;
            }
        }
        Some(ColorImage::from_rgba_premultiplied(
            [width as usize, height as usize],
            &pixels,
        ))
    }

    pub fn drives() -> Vec<Drive> {
        // SAFETY: takes no arguments.
        let mask = unsafe { GetLogicalDrives() };
        (0..26u8)
            .filter(|bit| mask & (1 << bit) != 0)
            .filter_map(|bit| drive(char::from(b'A' + bit)))
            .collect()
    }

    fn drive(letter: char) -> Option<Drive> {
        let root = format!("{letter}:\\");
        let name = HSTRING::from(&root);
        let (mut total, mut free) = (0u64, 0u64);
        let mut volume = [0u16; 261];
        // SAFETY: the strings are terminated and the out pointers live through the calls.
        let (kind, ready) = unsafe {
            let kind = GetDriveTypeW(PCWSTR(name.as_ptr()));
            let ready = GetDiskFreeSpaceExW(&name, Some(&mut free), Some(&mut total), None).is_ok();
            let _ = GetVolumeInformationW(&name, Some(&mut volume), None, None, None, None);
            (kind, ready)
        };
        // An empty card reader or optical drive has a letter but no contents.
        if !ready && kind != DRIVE_REMOTE {
            return None;
        }
        let end = volume.iter().position(|&c| c == 0).unwrap_or(0);
        let mut label = String::from_utf16_lossy(&volume[..end]);
        if label.is_empty() {
            label = if kind == DRIVE_REMOTE {
                "Network Drive".to_owned()
            } else {
                "Local Disk".to_owned()
            };
        }
        Some(Drive {
            path: PathBuf::from(root),
            label: format!("{label} ({letter}:)"),
            total,
            free,
            network: kind == DRIVE_REMOTE,
        })
    }

    pub fn wsl_distributions() -> Vec<String> {
        let output = std::process::Command::new("reg")
            .args([
                "query",
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Lxss",
                "/s",
                "/v",
                "DistributionName",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
        let Ok(output) = output else {
            return Vec::new();
        };
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter_map(|line| line.trim().strip_prefix("DistributionName"))
            .filter_map(|rest| rest.trim().strip_prefix("REG_SZ"))
            .map(|name| name.trim().to_owned())
            // Docker's internal distributions are not for browsing.
            .filter(|name| !name.starts_with("docker-"))
            .collect()
    }
}

#[cfg(not(windows))]
mod system {
    use super::Drive;
    use eframe::egui::ColorImage;
    use std::path::{Path, PathBuf};

    pub fn initialize_com() {}

    pub fn picture(_path: &Path, _pixels: u32) -> Option<ColorImage> {
        None
    }

    pub fn drives() -> Vec<Drive> {
        vec![Drive {
            path: PathBuf::from("/"),
            label: "File system".to_owned(),
            total: 0,
            free: 0,
            network: false,
        }]
    }

    pub fn wsl_distributions() -> Vec<String> {
        Vec::new()
    }
}
