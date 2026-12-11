//! Loads the category lists (R4) from `<dir>/<category>.txt`, one file per
//! known category, in hosts format or one domain per line. The files are
//! written by `mofaam-update-lists` (weekly timer). They are checked every
//! 10 seconds and reloaded when one changes, so an update needs no restart.

use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::{Duration, SystemTime};

use mofaam_core::engine::{parse_list, CategoryLists, KNOWN_CATEGORIES};

use crate::daemon::log;

pub const DEFAULT_DIR: &str = "/var/lib/mofaam/categories";
const CHECK_EVERY: Duration = Duration::from_secs(10);
/// Bigger files are ignored: the largest real list is about 2 MB.
const MAX_FILE: u64 = 64 * 1024 * 1024;

/// What the files looked like at the last load: (size, modified) each.
type Signature = Vec<Option<(u64, SystemTime)>>;

fn path(dir: &Path, category: &str) -> PathBuf {
    dir.join(format!("{category}.txt"))
}

fn signature(dir: &Path) -> Signature {
    KNOWN_CATEGORIES
        .iter()
        .map(|c| {
            let m = std::fs::metadata(path(dir, c)).ok()?;
            Some((m.len(), m.modified().ok()?))
        })
        .collect()
}

pub fn load(dir: &Path) -> CategoryLists {
    let mut lists = CategoryLists::default();
    for c in KNOWN_CATEGORIES {
        let p = path(dir, c);
        match std::fs::metadata(&p) {
            Ok(m) if m.len() > MAX_FILE => {
                log(&format!(
                    "category list {} is too big, skipped",
                    p.display()
                ));
            }
            Ok(_) => match std::fs::read_to_string(&p) {
                Ok(text) => lists.add(c, parse_list(&text)),
                Err(e) => log(&format!("category list {}: {e}", p.display())),
            },
            // A missing list is normal before the first update.
            Err(_) => {}
        }
    }
    let counts: Vec<String> = lists
        .counts()
        .iter()
        .map(|(c, n)| format!("{c} {n}"))
        .collect();
    if counts.is_empty() {
        log(&format!("no category lists in {}", dir.display()));
    } else {
        log(&format!("category lists loaded: {}", counts.join(", ")));
    }
    lists
}

/// Loads the lists now, then reloads them in the background when they change.
pub fn watch(dir: PathBuf, target: Arc<RwLock<CategoryLists>>) {
    let mut seen = signature(&dir);
    *target.write().unwrap_or_else(|p| p.into_inner()) = load(&dir);
    std::thread::spawn(move || loop {
        std::thread::sleep(CHECK_EVERY);
        let now = signature(&dir);
        if now != seen {
            seen = now;
            // Parse outside the lock: DNS answers keep using the old lists.
            let fresh = load(&dir);
            *target.write().unwrap_or_else(|p| p.into_inner()) = fresh;
        }
    });
}
