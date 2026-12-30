//! Disk cache inspector and LRU eviction manager for Packpilot's regenerable caches.
//! Never touches user settings, chats, memories, collections, attachments, or logs.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

const ICON_DIRS: [&str; 2] = ["mod_icons_cache", "pack_icons_cache"];
const CACHE_FILES: [&str; 3] = ["jar_meta_cache.json", "calendar_cache.json", "cli_models_cache.json"];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CacheStats {
    pub total_bytes: u64,
    pub file_count: usize,
    pub icons_bytes: u64,
    pub jar_cache_bytes: u64,
    pub other_bytes: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PruneResult {
    pub removed_files: usize,
    pub freed_bytes: u64,
    pub remaining_bytes: u64,
}

struct CachedItem {
    path: PathBuf,
    size: u64,
    mtime: (u64, u32),
    is_jar_cache: bool,
}

fn file_mtime(meta: &fs::Metadata) -> (u64, u32) {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| (d.as_secs(), d.subsec_nanos()))
        .unwrap_or((0, 0))
}

fn collect_dir_files(dir: &Path, out: &mut Vec<CachedItem>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for entry in rd.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else { continue };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            collect_dir_files(&path, out);
        } else if meta.is_file() {
            out.push(CachedItem {
                path,
                size: meta.len(),
                mtime: file_mtime(&meta),
                is_jar_cache: false,
            });
        }
    }
}

fn collect_all(root: &Path) -> (Vec<CachedItem>, CacheStats) {
    let mut items = Vec::new();
    let mut stats = CacheStats::default();
    for dir_name in ICON_DIRS {
        let before = items.len();
        collect_dir_files(&root.join(dir_name), &mut items);
        let dir_bytes: u64 = items[before..].iter().map(|i| i.size).sum();
        stats.icons_bytes += dir_bytes;
    }
    for file_name in CACHE_FILES {
        let path = root.join(file_name);
        let Ok(meta) = fs::symlink_metadata(&path) else { continue };
        if meta.is_file() && !meta.file_type().is_symlink() {
            let size = meta.len();
            let is_jar = file_name == "jar_meta_cache.json";
            if is_jar {
                stats.jar_cache_bytes += size;
            } else {
                stats.other_bytes += size;
            }
            items.push(CachedItem {
                path,
                size,
                mtime: file_mtime(&meta),
                is_jar_cache: is_jar,
            });
        }
    }
    stats.file_count = items.len();
    stats.total_bytes = stats.icons_bytes + stats.jar_cache_bytes + stats.other_bytes;
    (items, stats)
}

pub fn inspect_in(root: &Path) -> CacheStats {
    collect_all(root).1
}

pub fn inspect() -> CacheStats {
    inspect_in(&super::data_dir())
}

pub fn enforce_limit_in(root: &Path, max_bytes: u64) -> Result<PruneResult, String> {
    let (mut items, stats) = collect_all(root);
    if stats.total_bytes <= max_bytes {
        return Ok(PruneResult {
            removed_files: 0,
            freed_bytes: 0,
            remaining_bytes: stats.total_bytes,
        });
    }
    // Evict oldest files first (LRU by modification timestamp).
    items.sort_by_key(|i| (i.mtime, i.path.clone()));
    let mut remaining = stats.total_bytes;
    let mut removed_files = 0usize;
    let mut freed_bytes = 0u64;
    for item in items {
        if remaining <= max_bytes {
            break;
        }
        if fs::remove_file(&item.path).is_ok() {
            remaining = remaining.saturating_sub(item.size);
            freed_bytes += item.size;
            removed_files += 1;
            if item.is_jar_cache && root == super::data_dir() {
                super::jar_cache::clear();
            }
        }
    }
    Ok(PruneResult {
        removed_files,
        freed_bytes,
        remaining_bytes: remaining,
    })
}

pub fn enforce_limit(limit_mb: u32) -> Result<PruneResult, String> {
    let clamped_mb = limit_mb.clamp(32, 4096) as u64;
    enforce_limit_in(&super::data_dir(), clamped_mb * 1024 * 1024)
}

pub fn clear_in(root: &Path) -> Result<PruneResult, String> {
    let (items, stats) = collect_all(root);
    let mut removed_files = 0usize;
    let mut freed_bytes = 0u64;
    for item in items {
        if fs::remove_file(&item.path).is_ok() {
            removed_files += 1;
            freed_bytes += item.size;
        }
    }
    if root == super::data_dir() {
        super::jar_cache::clear();
    }
    Ok(PruneResult {
        removed_files,
        freed_bytes,
        remaining_bytes: stats.total_bytes.saturating_sub(freed_bytes),
    })
}

pub fn clear() -> Result<PruneResult, String> {
    clear_in(&super::data_dir())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime};

    fn write_with_age(path: &Path, data: &[u8], age_secs: u64) {
        fs::write(path, data).unwrap();
        let ts = SystemTime::now() - Duration::from_secs(age_secs);
        let f = fs::File::options().write(true).open(path).unwrap();
        f.set_modified(ts).unwrap();
    }

    #[test]
    fn lru_eviction_and_clear_preserve_user_data() {
        let dir = std::env::temp_dir().join(format!("pp-disk-cache-{}-{}", std::process::id(), crate::storage::now_secs()));
        let _ = fs::remove_dir_all(&dir);
        let icons = dir.join("mod_icons_cache");
        let chats = dir.join("chats");
        fs::create_dir_all(&icons).unwrap();
        fs::create_dir_all(&chats).unwrap();

        // Protected user files that must never be touched.
        fs::write(dir.join("settings.json"), b"{\"provider\":\"openai\"}").unwrap();
        fs::write(chats.join("chat-1.json"), b"{\"id\":\"1\"}").unwrap();

        // Cache files with deterministic modification times (oldest -> newest).
        let old_icon = icons.join("old.png");
        let mid_icon = icons.join("mid.png");
        let new_icon = icons.join("new.png");
        write_with_age(&old_icon, &vec![1u8; 600], 300);
        write_with_age(&mid_icon, &vec![2u8; 600], 200);
        write_with_age(&new_icon, &vec![3u8; 600], 50);
        write_with_age(&dir.join("jar_meta_cache.json"), &vec![4u8; 400], 10);

        let stats = inspect_in(&dir);
        assert_eq!(stats.file_count, 4);
        assert_eq!(stats.icons_bytes, 1800);
        assert_eq!(stats.jar_cache_bytes, 400);
        assert_eq!(stats.total_bytes, 2200);

        // Enforce 1100-byte cap: old_icon (600) + mid_icon (600) evicted -> 1000 bytes left.
        let pruned = enforce_limit_in(&dir, 1100).unwrap();
        assert_eq!(pruned.remaining_bytes, 1000);
        assert_eq!(pruned.removed_files, 2);
        assert!(!old_icon.exists());
        assert!(!mid_icon.exists());
        assert!(new_icon.exists());
        assert!(dir.join("jar_meta_cache.json").is_file());
        assert!(dir.join("settings.json").is_file());
        assert!(chats.join("chat-1.json").is_file());

        // Clear all caches while keeping user data intact.
        let cleared = clear_in(&dir).unwrap();
        assert_eq!(cleared.remaining_bytes, 0);
        assert_eq!(inspect_in(&dir).total_bytes, 0);
        assert!(dir.join("settings.json").is_file());
        assert!(chats.join("chat-1.json").is_file());

        let _ = fs::remove_dir_all(&dir);
    }
}
