//! Persistent cache of parsed `.jar` metadata keyed by `(path, file_size, mtime)`.
//! Avoids reopening and unzipping hundreds of unchanged mods on every pack inspection.

use crate::health::JarMeta;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::UNIX_EPOCH;

const CACHE_VERSION: u32 = 1;
const MAX_ENTRIES: usize = 4_000;

#[derive(Clone, Debug, Serialize, Deserialize)]
struct JarCacheEntry {
    size: u64,
    mtime_secs: u64,
    mtime_nanos: u32,
    last_used: u64,
    meta: JarMeta,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct JarCacheFile {
    version: u32,
    entries: HashMap<String, JarCacheEntry>,
}

impl Default for JarCacheFile {
    fn default() -> Self {
        Self { version: CACHE_VERSION, entries: HashMap::new() }
    }
}

struct JarMetaCache {
    path: PathBuf,
    data: JarCacheFile,
    dirty: bool,
}

fn cache_key(path: &Path) -> String {
    let raw = path.to_string_lossy().replace('\\', "/");
    #[cfg(windows)]
    {
        raw.to_ascii_lowercase()
    }
    #[cfg(not(windows))]
    {
        raw
    }
}

fn file_stamp(path: &Path) -> Option<(u64, u64, u32)> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let dur = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    Some((meta.len(), dur.as_secs(), dur.subsec_nanos()))
}

impl JarMetaCache {
    fn load(path: PathBuf) -> Self {
        let data = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<JarCacheFile>(&bytes).ok())
            .filter(|f| f.version == CACHE_VERSION)
            .unwrap_or_default();
        Self { path, data, dirty: false }
    }

    fn get_or_parse(&mut self, path: &Path, parse: impl FnOnce(&Path) -> Option<JarMeta>) -> Option<JarMeta> {
        let Some((size, mtime_secs, mtime_nanos)) = file_stamp(path) else {
            return parse(path);
        };
        let key = cache_key(path);
        let now = super::now_secs();
        if let Some(entry) = self.data.entries.get_mut(&key) {
            if entry.size == size && entry.mtime_secs == mtime_secs && entry.mtime_nanos == mtime_nanos {
                entry.last_used = now;
                return Some(entry.meta.clone());
            }
        }
        let parsed = parse(path)?;
        self.data.entries.insert(
            key,
            JarCacheEntry { size, mtime_secs, mtime_nanos, last_used: now, meta: parsed.clone() },
        );
        self.dirty = true;
        Some(parsed)
    }

    fn prune_to(&mut self, max_entries: usize) {
        if self.data.entries.len() <= max_entries {
            return;
        }
        let mut by_age: Vec<(String, u64)> = self
            .data
            .entries
            .iter()
            .map(|(k, v)| (k.clone(), v.last_used))
            .collect();
        by_age.sort_by_key(|(_, ts)| *ts);
        let remove_n = self.data.entries.len().saturating_sub(max_entries);
        for (k, _) in by_age.into_iter().take(remove_n) {
            self.data.entries.remove(&k);
        }
        self.dirty = true;
    }

    fn flush(&mut self) {
        if !self.dirty {
            return;
        }
        self.prune_to(MAX_ENTRIES);
        if let Some(parent) = self.path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(bytes) = serde_json::to_vec(&self.data) {
            if super::atomic_write(&self.path, &bytes).is_ok() {
                self.dirty = false;
            }
        }
    }

    fn clear(&mut self) {
        self.data.entries.clear();
        self.dirty = false;
        let _ = std::fs::remove_file(&self.path);
    }
}

fn global_cache() -> &'static Mutex<JarMetaCache> {
    static CACHE: OnceLock<Mutex<JarMetaCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(JarMetaCache::load(super::data_dir().join("jar_meta_cache.json"))))
}

pub fn get_or_parse(path: &Path, parse: impl FnOnce(&Path) -> Option<JarMeta>) -> Option<JarMeta> {
    let Ok(mut guard) = global_cache().lock() else {
        return parse(path);
    };
    guard.get_or_parse(path, parse)
}

pub fn flush() {
    if let Ok(mut guard) = global_cache().lock() {
        guard.flush();
    }
}

pub fn clear() {
    if let Ok(mut guard) = global_cache().lock() {
        guard.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn caches_hits_invalidates_on_change_and_enforces_lru() {
        let dir = std::env::temp_dir().join(format!("pp-jar-cache-{}-{}", std::process::id(), crate::storage::now_secs()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let jar_a = dir.join("a.jar");
        let jar_b = dir.join("b.jar");
        std::fs::write(&jar_a, b"v1").unwrap();
        std::fs::write(&jar_b, b"b1").unwrap();

        let cache_path = dir.join("jar_meta_cache.json");
        let calls = Cell::new(0usize);
        let parse = |p: &Path| {
            calls.set(calls.get() + 1);
            Some(JarMeta {
                file: p.file_name().unwrap().to_string_lossy().into(),
                mod_ids: vec![format!("mod-{}", calls.get())],
                ..Default::default()
            })
        };

        let mut cache = JarMetaCache::load(cache_path.clone());
        let m1 = cache.get_or_parse(&jar_a, parse).unwrap();
        let m2 = cache.get_or_parse(&jar_a, parse).unwrap();
        assert_eq!(calls.get(), 1);
        assert_eq!(m1.mod_ids, m2.mod_ids);
        cache.flush();
        assert!(cache_path.is_file());

        // Reloading from disk serves a hit without re-parsing.
        let mut reloaded = JarMetaCache::load(cache_path.clone());
        let m3 = reloaded.get_or_parse(&jar_a, parse).unwrap();
        assert_eq!(calls.get(), 1);
        assert_eq!(m3.mod_ids, m1.mod_ids);

        // Changing file size invalidates the cached entry.
        std::fs::write(&jar_a, b"version-2-longer").unwrap();
        let m4 = reloaded.get_or_parse(&jar_a, parse).unwrap();
        assert_eq!(calls.get(), 2);
        assert_ne!(m4.mod_ids, m1.mod_ids);

        // LRU cap evicts the oldest entry.
        reloaded.get_or_parse(&jar_b, parse).unwrap();
        if let Some(e) = reloaded.data.entries.get_mut(&cache_key(&jar_a)) {
            e.last_used = 10;
        }
        if let Some(e) = reloaded.data.entries.get_mut(&cache_key(&jar_b)) {
            e.last_used = 20;
        }
        reloaded.prune_to(1);
        assert_eq!(reloaded.data.entries.len(), 1);
        assert!(reloaded.data.entries.contains_key(&cache_key(&jar_b)));

        // Corrupted JSON falls back cleanly.
        std::fs::write(&cache_path, b"{not json").unwrap();
        let recovered = JarMetaCache::load(cache_path);
        assert!(recovered.data.entries.is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn rc_stress_jar_and_cache_migration() {
    use crate::{health::parse_jar_meta_uncached, rc_stress::archive};
    use std::fs;
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("fixture.jar");
    let path = tmp.path().join("jar_meta_cache.json");
    let mut cache = JarMetaCache::load(path.clone());
    let mut bytes = archive(&[
        ("fabric.mod.json", b"{\"id\":\"sample\""),
        ("fabric.mod.js0n", b"\xff\0"),
        ("META-INF/mods.toml", b"[[mods]]\r\nmodId=\""),
        ("META-INF/neoforge.mods.toml", b"[[dependencies.a]\n\0"),
    ]);
    // ZipWriter rejects duplicate names. Rename the equal-length alias in both headers.
    let alias = b"fabric.mod.js0n";
    while let Some(i) = bytes.windows(alias.len()).position(|w| w == alias) {
        bytes[i..i+alias.len()].copy_from_slice(b"fabric.mod.json");
    }
    for len in [0, 1, 16, bytes.len()/2, bytes.len()-1] {
        fs::write(&file, &bytes[..len]).unwrap();
        assert!(cache.get_or_parse(&file, parse_jar_meta_uncached).is_none());
    }
    fs::write(&file, bytes).unwrap();
    assert!(cache.get_or_parse(&file, parse_jar_meta_uncached).is_some());
    cache.flush();
    let mut old: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    old["version"] = 0.into();
    for bad in [old.to_string(), "{truncated".into()] {
        fs::write(&path, bad).unwrap();
        let mut cache = JarMetaCache::load(path.clone());
        assert!(cache.data.entries.is_empty());
        cache.get_or_parse(&file, parse_jar_meta_uncached).unwrap();
        cache.flush();
        let mut reloaded = JarMetaCache::load(path.clone());
        assert!(reloaded.get_or_parse(&file, |_| panic!("cache miss")).is_some());
    }
}
