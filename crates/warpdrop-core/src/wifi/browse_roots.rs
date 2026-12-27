use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrowseRoot {
    pub id: String,
    pub label: String,
    pub path: PathBuf,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrowseRootStatus {
    pub id: String,
    pub label: String,
    pub path: String,
    pub free_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
}

impl BrowseRoot {
    pub fn with_status(&self) -> BrowseRootStatus {
        let (free_bytes, total_bytes) = disk_space(&self.path);
        BrowseRootStatus {
            id: self.id.clone(),
            label: self.label.clone(),
            path: self.path.to_string_lossy().into_owned(),
            free_bytes,
            total_bytes,
        }
    }
}

/// Detects sensible browseable storage roots for Linux, macOS, Windows, and Android.
pub fn detect_default_roots() -> Vec<BrowseRoot> {
    let mut roots = Vec::new();
    let mut seen = HashSet::new();
    let mut push = |id: &str, label: &str, path: PathBuf| {
        if !path.is_dir() {
            return;
        }
        let key = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
        if seen.insert(key) {
            roots.push(BrowseRoot {
                id: id.to_string(),
                label: label.to_string(),
                path,
            });
        }
    };

    #[cfg(target_os = "android")]
    {
        push(
            "internal",
            "Internal Storage",
            PathBuf::from("/storage/emulated/0"),
        );
        if let Ok(entries) = fs::read_dir("/storage") {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if name == "emulated" || name == "self" || name.starts_with('.') {
                    continue;
                }
                let p = entry.path();
                if p.is_dir() {
                    let id = format!("ext-{name}");
                    push(&id, &name, p);
                }
            }
        }
    }

    #[cfg(all(unix, not(target_os = "android")))]
    {
        if let Ok(home) = std::env::var("HOME") {
            let hp = PathBuf::from(&home);
            let dl = hp.join("Downloads");
            if dl.is_dir() {
                push("downloads", "Downloads", dl);
            }
            push("home", "Home", hp);
        }
        #[cfg(target_os = "macos")]
        scan_mount_dir("/Volumes", "vol", &mut push);
        #[cfg(target_os = "linux")]
        {
            scan_mount_dir("/mnt", "mnt", &mut push);
            if let Ok(user) = std::env::var("USER") {
                let media_dir = format!("/run/media/{user}");
                scan_mount_dir(&media_dir, "media", &mut push);
            }
        }
    }

    #[cfg(windows)]
    {
        if let Ok(profile) = std::env::var("USERPROFILE") {
            let hp = PathBuf::from(&profile);
            let dl = hp.join("Downloads");
            if dl.is_dir() {
                push("downloads", "Downloads", dl);
            }
            push("home", "Home", hp);
        }
        for letter in b'C'..=b'Z' {
            let drive = format!("{}:\\", letter as char);
            let p = PathBuf::from(&drive);
            if p.is_dir() {
                let id = format!("drive-{}", (letter as char).to_ascii_lowercase());
                let label = format!("Drive ({}:)", letter as char);
                push(&id, &label, p);
            }
        }
    }

    drop(push);
    if roots.is_empty() {
        if let Ok(cwd) = std::env::current_dir() {
            roots.push(BrowseRoot {
                id: "cwd".to_string(),
                label: "Current Folder".to_string(),
                path: cwd,
            });
        }
    }
    roots
}

#[cfg(all(unix, not(target_os = "android")))]
fn scan_mount_dir<F>(base: &str, prefix: &str, push: &mut F)
where
    F: FnMut(&str, &str, PathBuf),
{
    let Ok(entries) = fs::read_dir(base) else {
        return;
    };
    let mut items: Vec<_> = entries.flatten().collect();
    items.sort_by_key(|e| e.file_name());
    for entry in items {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        if path.is_dir() {
            let id = format!("{prefix}-{}", slug(&name));
            push(&id, &name, path);
        }
    }
}

#[cfg(all(unix, not(target_os = "android")))]
fn slug(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect()
}

/// Returns `(free_bytes, total_bytes)` for the filesystem holding `path`.
#[cfg(unix)]
pub fn disk_space(path: &Path) -> (Option<u64>, Option<u64>) {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let Ok(c_path) = CString::new(path.as_os_str().as_bytes()) else {
        return (None, None);
    };
    unsafe {
        let mut stat: libc::statvfs = std::mem::zeroed();
        if libc::statvfs(c_path.as_ptr(), &mut stat) == 0 {
            let block = stat.f_frsize as u64;
            let total = (stat.f_blocks as u64).saturating_mul(block);
            let free = (stat.f_bavail as u64).saturating_mul(block);
            (Some(free), Some(total))
        } else {
            (None, None)
        }
    }
}

#[cfg(not(unix))]
pub fn disk_space(_path: &Path) -> (Option<u64>, Option<u64>) {
    (None, None)
}
