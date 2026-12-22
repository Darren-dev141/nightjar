//! Offline disk cache for Host Hub Sync (`<store_dir>/hub/<host_id>/{snapshot,outbox,cover_etags}.json`)
//! and ETag-backed cover art writes into `Store::art_path`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use nightjar_core::hosts::io::write_atomic;
use nightjar_core::http::native_api::hub::HubSnapshot;
use nightjar_policy::hub_sync::OutboxOp;

use crate::config::{HostRecord, Store};

/// Loaded per-host offline hub state from disk.
#[derive(Clone, Debug, Default)]
pub struct CachedHub {
    pub snapshot: Option<HubSnapshot>,
    pub outbox: Vec<OutboxOp>,
    pub cover_etags: BTreeMap<u32, String>,
}

fn host_dir(store_dir: &Path, unique_id: &str) -> PathBuf {
    // A dot was impossible in legacy names. A bounded lowercase digest keeps two
    // opaque keys distinct even on a case-insensitive filesystem.
    let key = nightjar_core::update::sha256_hex(unique_id.as_bytes());
    store_dir.join("hub").join(format!("pc.{key}"))
}

/// Older clients saved the outbox separately from its snapshot. A matching snapshot
/// cannot prove ownership if more than one saved PC could write to the same folder.
pub(super) fn migrate_host_caches<'a>(
    store: &Store,
    records: impl IntoIterator<Item = &'a mut HostRecord>,
) {
    if store.is_read_only() {
        return;
    }
    const SHARED: &str = "desktop_shared_legacy_hub";
    let mut groups = BTreeMap::<_, Vec<_>>::new();
    for pc in records {
        let key = &pc.unique_id;
        if key.is_empty() || key != pc.server_id() {
            continue;
        }
        let old_name: String = key
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let old = store.dir().join("hub").join(old_name);
        let Ok(meta) = std::fs::symlink_metadata(&old) else {
            continue;
        };
        if !meta.is_dir() {
            continue;
        }
        // Unix filesystems can fold case. Compare the actual device and inode.
        #[cfg(unix)]
        let identity = {
            use std::os::unix::fs::MetadataExt;
            (meta.dev(), meta.ino())
        };
        // Without Unix inode numbers, use the final path Windows returns for the opened folder.
        #[cfg(not(unix))]
        let Ok(identity) = old.canonicalize() else {
            continue;
        };
        groups.entry(identity).or_default().push((pc, old));
    }
    for group in groups.into_values() {
        let shared = group.len() > 1;
        for (pc, old) in group {
            let key = &pc.unique_id;
            let target = host_dir(store.dir(), key);
            // Write next to the new cache. The legacy folder may be read-only.
            let marker = target.with_added_extension("shared");
            if shared || pc.extra.get(SHARED).and_then(|v| v.as_str()) == Some(key.as_str()) {
                // Removing one PC later must not release another PC's queued writes.
                if let Err(e) = std::fs::File::create_new(marker)
                    && e.kind() != std::io::ErrorKind::AlreadyExists
                {
                    // If the cache is read-only, keep the exclusion in the host
                    // record. A later PC removal saves it with the surviving list.
                    pc.extra.insert(SHARED.into(), key.clone().into());
                }
                continue;
            }
            if pc.server_certificate.is_some()
                && matches!(marker.symlink_metadata(), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
                && read_snapshot(&old).is_some_and(|s| s.host_unique_id == *key)
                && match target.try_exists() {
                    Ok(false) => std::fs::rename(&old, &target).is_err(),
                    Ok(true) => take_over_outbox(&old, &target).is_err(),
                    Err(_) => false,
                }
            {
                eprintln!(
                    "nightjar: could not move the old Hub cache. Queued changes remain in the old folder."
                );
            }
        }
    }
}

/// An older client ran again after the move and queued changes in its own folder. They are taken
/// out of it before they are added here, so that no later start can queue them once more.
fn take_over_outbox(old: &Path, target: &Path) -> std::io::Result<()> {
    fn read(path: &Path) -> std::io::Result<Vec<OutboxOp>> {
        match std::fs::read(path) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(e),
        }
    }
    let (from, to) = (old.join("outbox.json"), target.join("outbox.json"));
    let queued = read(&from)?;
    if queued.is_empty() {
        return Ok(());
    }
    let mut ops = read(&to)?;
    ops.extend(queued);
    ops.sort_by_key(|op| match op {
        OutboxOp::Put { queued_unix_ms, .. } | OutboxOp::Delete { queued_unix_ms, .. } => {
            *queued_unix_ms
        }
    });
    let taken = old.join("outbox.taken.json");
    std::fs::rename(&from, &taken)?;
    write_outbox(&to, &ops).inspect_err(|_| {
        let _ = std::fs::rename(&taken, &from);
    })?;
    let _ = std::fs::remove_file(&taken);
    Ok(())
}

fn read_snapshot(dir: &Path) -> Option<HubSnapshot> {
    let bytes = std::fs::read(dir.join("snapshot.json")).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn atomic_write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, bytes)?;
    match std::fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(_) => {
            let _ = std::fs::remove_file(path);
            let res = std::fs::rename(&tmp, path);
            if res.is_err() {
                let _ = std::fs::remove_file(&tmp);
            }
            res
        }
    }
}

fn write_json<T: serde::Serialize + ?Sized>(path: &Path, value: &T) -> std::io::Result<()> {
    let bytes = serde_json::to_vec(value)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    atomic_write(path, &bytes)
}

/// The changes the player made that the PC doesn't have yet exist only here, unlike the caches beside
/// them: flushed to disk, and never without the earlier file in between. The interface and the sync
/// thread can both save at once.
fn write_outbox(path: &Path, outbox: &[OutboxOp]) -> std::io::Result<()> {
    write_atomic(path, &serde_json::to_vec(outbox)?, true)
}

pub fn load_host_cache(store_dir: &Path, unique_id: &str) -> CachedHub {
    // Orphaned cover downloads (`<app>-<version>.img.tmp` from an interrupted
    // save) are swept when the cache is armed; a fresh one may still be landing.
    if let Ok(store) = Store::at(store_dir.to_path_buf())
        && let Some(dir) = store.art_path(unique_id, 0, "").parent()
    {
        sweep_cover_tmps_at(dir, std::time::SystemTime::now());
    }
    let dir = host_dir(store_dir, unique_id);
    let snapshot = read_snapshot(&dir);
    let outbox = std::fs::read(dir.join("outbox.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<Vec<OutboxOp>>(&b).ok())
        .unwrap_or_default();
    let cover_etags = std::fs::read(dir.join("cover_etags.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<BTreeMap<u32, String>>(&b).ok())
        .unwrap_or_default();
    CachedHub {
        snapshot,
        outbox,
        cover_etags,
    }
}

pub fn save_snapshot(
    store_dir: &Path,
    unique_id: &str,
    snapshot: Option<&HubSnapshot>,
) -> std::io::Result<()> {
    let path = host_dir(store_dir, unique_id).join("snapshot.json");
    match snapshot {
        Some(snap) => write_json(&path, snap),
        None => match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        },
    }
}

pub fn save_outbox(store_dir: &Path, unique_id: &str, outbox: &[OutboxOp]) -> std::io::Result<()> {
    let path = host_dir(store_dir, unique_id).join("outbox.json");
    if outbox.is_empty() {
        return match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        };
    }
    write_outbox(&path, outbox)
}

pub fn save_cover_etags(
    store_dir: &Path,
    unique_id: &str,
    etags: &BTreeMap<u32, String>,
) -> std::io::Result<()> {
    let path = host_dir(store_dir, unique_id).join("cover_etags.json");
    write_json(&path, etags)
}

/// Validates and writes downloaded cover bytes atomically to `store.art_path` for `covers.rs`.
pub fn save_cover_to_art(
    store_dir: &Path,
    unique_id: &str,
    app_id: u32,
    cover_version: &str,
    bytes: &[u8],
) -> std::io::Result<bool> {
    if bytes.is_empty() || nightjar_core::http::is_placeholder_box_art(bytes) {
        return Ok(false);
    }
    let store = Store::at(store_dir.to_path_buf())?;
    let app = app_id as i32;
    let target = store.art_path(unique_id, app, cover_version);
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)?;
    }
    write_cover_atomic(&target, bytes)?;
    let bare = store.art_path(unique_id, app, "");
    if !cover_version.is_empty() {
        // Refresh the version-less copy on every newer version: it is what a
        // version-less read gets, so writing it only once would serve the first
        // cover ever fetched forever. Write atomically so a crash never leaves a
        // truncated cover image behind.
        let _ = write_cover_atomic(&bare, bytes);
    }
    if let Some(dir) = target.parent() {
        prune_superseded_covers(dir, app, &target, &bare);
    }
    Ok(true)
}

fn write_cover_atomic(dest: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut name = dest.file_name().unwrap_or_default().to_os_string();
    name.push(".img.tmp");
    let tmp = dest.with_file_name(name);
    std::fs::write(&tmp, bytes)?;
    if std::fs::rename(&tmp, dest).is_err() {
        let _ = std::fs::remove_file(dest);
        if let Err(err) = std::fs::rename(&tmp, dest) {
            let _ = std::fs::remove_file(&tmp);
            return Err(err);
        }
    }
    Ok(())
}

/// Age after which a `.img.tmp` or a cover's part file beside the art cache is an orphan of
/// an interrupted save, not one still landing.
const STALE_COVER_TMP_AGE: std::time::Duration = std::time::Duration::from_secs(60 * 60);

/// Whether `name` is a part file of the launcher's own cover downloads
/// (`covers::cover_part_path`): `<app>[-<version>].img.<pid>.<n>.part`.
fn is_cover_part_name(name: &str) -> bool {
    name.strip_suffix(".part")
        .and_then(|name| name.split_once(".img."))
        .is_some_and(|(_, ids)| ids.bytes().all(|b| b.is_ascii_digit() || b == b'.'))
}

/// Deletes stale `.img.tmp` and part files in `dir`; a fresh one may still be renamed into place.
fn sweep_cover_tmps_at(dir: &Path, now: std::time::SystemTime) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !name.ends_with(".img.tmp") && !is_cover_part_name(name) {
            continue;
        }
        let stale = entry
            .metadata()
            .ok()
            .and_then(|meta| meta.modified().ok())
            .and_then(|modified| now.duration_since(modified).ok())
            .is_some_and(|age| age > STALE_COVER_TMP_AGE);
        if stale {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Removes the superseded box-art versions of `app_id` beside `keep` (and the bare
/// copy), so a hub-synced cover does not leave every version it ever had on disk.
/// Hero key art (`<app>-hero<version>.img`) is the hero cache's to prune.
fn prune_superseded_covers(dir: &Path, app_id: i32, keep: &Path, bare: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path == keep || path == bare {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if is_hero_art_name(name) {
            continue;
        }
        if art_app_of(name) == Some(app_id) {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// The app a cover file is of, by its name: `<app>.img` or `<app>-<version>.img`.
fn art_app_of(name: &str) -> Option<i32> {
    let stem = name.strip_suffix(".img")?;
    stem.parse()
        .ok()
        .or_else(|| stem.split('-').next().and_then(|head| head.parse().ok()))
}

/// Whether `name` is hero key art: `<app>-hero<version>.img` (`Store::art_path`
/// strips the dash from the hero version the covers pass it).
fn is_hero_art_name(name: &str) -> bool {
    name.strip_suffix(".img")
        .and_then(|stem| stem.split_once('-'))
        .is_some_and(|(_, rest)| rest.starts_with("hero"))
}

/// Removes persisted Hub Sync state when a PC is removed from the client.
pub fn clear_host_cache(store_dir: &Path, unique_id: &str) {
    if unique_id.is_empty() {
        return;
    }
    let _ = std::fs::remove_dir_all(host_dir(store_dir, unique_id));
}

#[cfg(test)]
mod tests {
    use super::*;
    use nightjar_core::http::native_api::hub::{ProfileScope, ProfileWrite};

    #[test]
    fn sibling_cache_cannot_alias_an_existing_literal_id() {
        let root = Path::new("store");
        assert_ne!(host_dir(root, "pc_123"), root.join("hub").join("pc_123"));
        assert_ne!(host_dir(root, "pc#123"), host_dir(root, "pc_123"));
        assert_ne!(host_dir(root, "pc#123"), host_dir(root, "pc%23123"));
        assert_ne!(
            host_dir(root, "pc").as_os_str().to_ascii_lowercase(),
            host_dir(root, "PC").as_os_str().to_ascii_lowercase()
        );
    }

    #[test]
    fn legacy_outbox_moves_only_with_a_matching_snapshot_and_an_unmarked_owner() {
        let dir = std::env::temp_dir().join(format!("nightjar-hub-upgrade-{}", std::process::id()));
        let store = Store::at(dir.clone()).unwrap();
        let old = dir.join("hub/pc_123");
        let outbox = vec![OutboxOp::Delete {
            id: "couch".into(),
            base_revision: 3,
            base: None,
            queued_unix_ms: 42,
        }];
        write_json(&old.join("outbox.json"), &outbox).unwrap();
        let mut pc = HostRecord {
            unique_id: "pc_123".into(),
            server_certificate: Some("pem".into()),
            ..Default::default()
        };
        migrate_host_caches(&store, [&mut pc]);
        assert!(load_host_cache(&dir, "pc_123").outbox.is_empty());
        assert!(old.join("outbox.json").is_file());

        let snap = HubSnapshot {
            host_unique_id: "pc#123".into(),
            ..Default::default()
        };
        write_json(&old.join("snapshot.json"), &snap).unwrap();
        migrate_host_caches(&store, [&mut pc]);
        assert!(load_host_cache(&dir, "pc_123").outbox.is_empty());
        pc.set_host_key("pc#123".into(), "pc");
        migrate_host_caches(&store, [&mut pc]);
        assert!(load_host_cache(&dir, "pc#123").outbox.is_empty());
        pc.set_host_key("pc#123".into(), "pc#123");
        migrate_host_caches(&store, [&mut pc]);
        assert_eq!(load_host_cache(&dir, "pc#123").outbox, outbox);
        assert!(!old.exists());
        clear_host_cache(&dir, "pc#123");
        migrate_host_caches(&store, [&mut pc]);
        assert!(load_host_cache(&dir, "pc#123").outbox.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The interface queues a change while the sync thread saves what is left of the queue: the two
    /// must not write the same temporary file, or one of them takes the queue away.
    #[test]
    fn a_queued_change_is_saved_beside_another_save_in_progress() {
        let dir = std::env::temp_dir().join(format!("nightjar-hub-two-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let change = OutboxOp::Put {
            id: "couch".into(),
            base_revision: 0,
            base: None,
            write: ProfileWrite {
                scope: ProfileScope::Device,
                name: "Couch".into(),
                ..Default::default()
            },
            queued_unix_ms: 1,
        };
        save_outbox(&dir, "pc-1", std::slice::from_ref(&change)).unwrap();
        // A folder in its place stands for the other save's file, whole on every system.
        std::fs::create_dir(host_dir(&dir, "pc-1").join("outbox.json.tmp")).unwrap();
        save_outbox(&dir, "pc-1", &[change.clone(), change]).unwrap();
        assert_eq!(load_host_cache(&dir, "pc-1").outbox.len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn edits_queued_after_going_back_to_an_older_client_are_sent_once() {
        let dir = std::env::temp_dir().join(format!("nightjar-hub-back-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = Store::at(dir.clone()).unwrap();
        let old = dir.join("hub/pc-1");
        let edit = |id: &str, queued_unix_ms: u64| OutboxOp::Delete {
            id: id.into(),
            base_revision: 3,
            base: None,
            queued_unix_ms,
        };
        let mut pc = HostRecord {
            unique_id: "pc-1".into(),
            server_certificate: Some("pem".into()),
            ..Default::default()
        };
        let snap = HubSnapshot {
            host_unique_id: "pc-1".into(),
            ..Default::default()
        };
        save_snapshot(&dir, "pc-1", Some(&snap)).unwrap();
        save_outbox(&dir, "pc-1", &[edit("couch", 10), edit("desk", 30)]).unwrap();
        write_json(&old.join("snapshot.json"), &snap).unwrap();
        write_json(&old.join("outbox.json"), &[edit("couch", 20)]).unwrap();
        migrate_host_caches(&store, [&mut pc]);
        let all = [edit("couch", 10), edit("couch", 20), edit("desk", 30)];
        assert_eq!(load_host_cache(&dir, "pc-1").outbox, all);
        // Sent by now: the next start has nothing to add.
        save_outbox(&dir, "pc-1", &[]).unwrap();
        migrate_host_caches(&store, [&mut pc]);
        assert!(load_host_cache(&dir, "pc-1").outbox.is_empty());
        // Another PC's folder and an unreadable file stay as they are.
        for (host, bytes) in [
            ("pc-2", serde_json::to_vec(&all).unwrap()),
            ("pc-1", b"[{".to_vec()),
        ] {
            let snap = HubSnapshot {
                host_unique_id: host.into(),
                ..Default::default()
            };
            write_json(&old.join("snapshot.json"), &snap).unwrap();
            std::fs::write(old.join("outbox.json"), &bytes).unwrap();
            migrate_host_caches(&store, [&mut pc]);
            assert!(load_host_cache(&dir, "pc-1").outbox.is_empty());
            assert_eq!(std::fs::read(old.join("outbox.json")).unwrap(), bytes);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn shared_legacy_directories_cannot_replay_edits_even_after_one_pc_is_removed() {
        let dir = std::env::temp_dir().join(format!("nightjar-hub-shared-{}", std::process::id()));
        let store = Store::at(dir.clone()).unwrap();
        let record = |id: &str| HostRecord {
            unique_id: id.into(),
            server_certificate: Some("pem".into()),
            ..Default::default()
        };
        for (id, other, folder) in [("pc#123", "pc_123", "pc_123"), ("PC", "pc", "PC")] {
            let old = dir.join("hub").join(folder);
            let mut a = record(id);
            let mut b = record(other);
            let snap = HubSnapshot {
                host_unique_id: id.into(),
                ..Default::default()
            };
            let outbox = vec![OutboxOp::Delete {
                id: "another-pcs-profile".into(),
                base_revision: 3,
                base: None,
                queued_unix_ms: 42,
            }];
            write_json(&old.join("snapshot.json"), &snap).unwrap();
            write_json(&old.join("outbox.json"), &outbox).unwrap();
            let other_dir = dir.join("hub").join(other);
            if !other_dir.try_exists().unwrap() {
                let second = HubSnapshot {
                    host_unique_id: other.into(),
                    ..Default::default()
                };
                let mut second_edits = outbox.clone();
                second_edits.push(outbox[0].clone());
                write_json(&other_dir.join("snapshot.json"), &second).unwrap();
                write_json(&other_dir.join("outbox.json"), &second_edits).unwrap();
                migrate_host_caches(&store, [&mut a, &mut b]);
                assert_eq!(load_host_cache(&dir, id).outbox, outbox);
                assert_eq!(load_host_cache(&dir, other).outbox, second_edits);
                continue;
            }
            let parent = dir.join("hub");
            let original = parent.metadata().unwrap().permissions();
            let mut read_only = original.clone();
            read_only.set_readonly(true);
            std::fs::set_permissions(&parent, read_only).unwrap();
            migrate_host_caches(&store, [&mut a, &mut b]);
            let registry = nightjar_core::hosts::HostStore::open(&dir);
            registry.save_records(&[a]).unwrap();
            std::fs::set_permissions(&parent, original).unwrap();
            let mut saved: Vec<HostRecord> = registry.load_records(|_| {});
            assert_eq!(saved.len(), 1);
            migrate_host_caches(&store, &mut saved);
            assert!(host_dir(&dir, id).with_added_extension("shared").is_file());
            assert!(load_host_cache(&dir, id).outbox.is_empty());
            assert!(load_host_cache(&dir, other).outbox.is_empty());
            assert_eq!(
                std::fs::read(old.join("outbox.json")).unwrap(),
                serde_json::to_vec(&outbox).unwrap()
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn round_trips_snapshot_outbox_cover_etags_and_art_file() {
        let dir = std::env::temp_dir().join(format!("nightjar-hub-cache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let snap = HubSnapshot {
            schema_version: 1,
            snapshot_revision: 9,
            host_unique_id: "uid-1".into(),
            ..Default::default()
        };
        let outbox = vec![OutboxOp::Put {
            id: "couch".into(),
            base_revision: 0,
            base: None,
            write: ProfileWrite {
                scope: ProfileScope::Device,
                name: "Couch".into(),
                ..Default::default()
            },
            queued_unix_ms: 42,
        }];
        let etags = BTreeMap::from([(1042u32, "sha256:abc".to_string())]);
        save_snapshot(&dir, "uid-1", Some(&snap)).unwrap();
        save_outbox(&dir, "uid-1", &outbox).unwrap();
        save_cover_etags(&dir, "uid-1", &etags).unwrap();

        let loaded = load_host_cache(&dir, "uid-1");
        assert_eq!(loaded.snapshot.unwrap().snapshot_revision, 9);
        assert_eq!(loaded.outbox.len(), 1);
        assert_eq!(
            loaded.cover_etags.get(&1042).map(String::as_str),
            Some("sha256:abc")
        );

        // Fake minimal PNG bytes write to Store::art_path and survive corrupt cleanup test.
        let mut png = vec![0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n'];
        png.extend_from_slice(&[0; 20]);
        assert!(save_cover_to_art(&dir, "uid-1", 1042, "v9", &png).unwrap());
        let store = Store::at(dir.clone()).unwrap();
        assert_eq!(
            std::fs::read(store.art_path("uid-1", 1042, "v9")).unwrap(),
            png
        );

        clear_host_cache(&dir, "uid-1");
        assert!(load_host_cache(&dir, "uid-1").snapshot.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_newer_cover_refreshes_the_bare_copy_and_prunes_the_old_version() {
        let dir =
            std::env::temp_dir().join(format!("nightjar-hub-cache-bare-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let first = vec![0x89, b'P', b'N', b'G', 1, 2, 3];
        let second = vec![0x89, b'P', b'N', b'G', 4, 5, 6, 7];
        assert!(save_cover_to_art(&dir, "uid-1", 1042, "v1", &first).unwrap());
        let store = Store::at(dir.clone()).unwrap();
        assert_eq!(
            std::fs::read(store.art_path("uid-1", 1042, "")).unwrap(),
            first
        );
        assert!(save_cover_to_art(&dir, "uid-1", 1042, "v2", &second).unwrap());
        assert_eq!(
            std::fs::read(store.art_path("uid-1", 1042, "")).unwrap(),
            second,
            "the bare copy follows the newer version, not the first fetch"
        );
        assert!(store.art_path("uid-1", 1042, "v2").exists());
        assert!(
            !store.art_path("uid-1", 1042, "v1").exists(),
            "the superseded version is pruned"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn stale_cover_tmps_are_swept_but_fresh_ones_stay() {
        let dir =
            std::env::temp_dir().join(format!("nightjar-hub-cache-tmp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let tmp = dir.join("1042-v1.img.tmp");
        // What `covers::cover_part_path` names the launcher's own downloads.
        let part = super::super::covers::cover_part_path(&dir.join("1042-v1.img"));
        let cover = dir.join("1042-v1.img");
        for path in [&tmp, &part, &cover] {
            std::fs::write(path, b"half a cover").unwrap();
        }
        let now = std::time::SystemTime::now();
        sweep_cover_tmps_at(&dir, now);
        assert!(tmp.exists(), "a fresh tmp may still be landing");
        assert!(part.exists(), "a fresh part may still be landing");
        sweep_cover_tmps_at(&dir, now + std::time::Duration::from_secs(60 * 60 + 1));
        assert!(!tmp.exists(), "a stale tmp is an orphan");
        assert!(!part.exists(), "a stale part is an orphan");
        assert!(cover.exists(), "a finished cover stays");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
