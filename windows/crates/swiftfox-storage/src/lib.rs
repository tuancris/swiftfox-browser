//! Local history and bookmark storage.
//! Lightweight, no telemetry, app-local only.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::path::PathBuf;
use uuid::Uuid;

pub mod passwords;
pub mod session;

/// `%LOCALAPPDATA%\SwiftFox`: every SwiftFox file lives here, on this PC only.
pub fn data_dir() -> PathBuf {
    let mut path = dirs::data_local_dir().unwrap_or_else(|| PathBuf::from("."));
    path.push("SwiftFox");
    let _ = fs::create_dir_all(&path);
    path
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryItem {
    pub id: Uuid,
    pub title: String,
    pub url: String,
    pub timestamp: DateTime<Utc>,
    pub visit_count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BookmarkItem {
    pub id: Uuid,
    pub title: String,
    pub url: String,
}

pub struct Store {
    history_path: PathBuf,
    bookmarks_path: PathBuf,
    history: Vec<HistoryItem>,
    bookmarks: Vec<BookmarkItem>,
    pub incognito: bool,
    history_revision: u64,
    bookmark_revision: u64,
}

impl Store {
    pub fn open(incognito: bool) -> Self {
        Self::open_at(data_dir(), incognito)
    }

    fn open_at(dir: PathBuf, incognito: bool) -> Self {
        let history_path = dir.join("history.json");
        let bookmarks_path = dir.join("bookmarks.json");

        let history = if !incognito {
            read_json(&history_path).unwrap_or_default()
        } else {
            Vec::new()
        };

        // Defaults for New Tab bookmark bar (hidden automatically on other pages)
        let bookmarks = read_json(&bookmarks_path).unwrap_or_else(|| {
            vec![
                BookmarkItem {
                    id: Uuid::new_v4(),
                    title: "Google".into(),
                    url: "https://www.google.com".into(),
                },
                BookmarkItem {
                    id: Uuid::new_v4(),
                    title: "GitHub".into(),
                    url: "https://github.com".into(),
                },
                BookmarkItem {
                    id: Uuid::new_v4(),
                    title: "YouTube".into(),
                    url: "https://www.youtube.com".into(),
                },
                BookmarkItem {
                    id: Uuid::new_v4(),
                    title: "Gmail".into(),
                    url: "https://mail.google.com".into(),
                },
            ]
        });
        Self {
            history_path,
            bookmarks_path,
            history,
            bookmarks,
            incognito,
            history_revision: 0,
            bookmark_revision: 0,
        }
    }

    pub fn add_history(&mut self, title: &str, url: &str) {
        if self.incognito || !(url.starts_with("http://") || url.starts_with("https://")) {
            return;
        }
        let Ok(_lock) = lock_for(&self.history_path) else {
            return;
        };
        if !reload_for_update(&self.history_path, &mut self.history) {
            return;
        }
        if let Some(existing) = self.history.iter_mut().find(|h| h.url == url) {
            existing.title = if title.is_empty() {
                existing.title.clone()
            } else {
                title.to_string()
            };
            existing.timestamp = Utc::now();
            existing.visit_count = existing.visit_count.saturating_add(1);
            let item = existing.clone();
            self.history.retain(|h| h.url != url);
            self.history.insert(0, item);
        } else {
            self.history.insert(
                0,
                HistoryItem {
                    id: Uuid::new_v4(),
                    title: if title.is_empty() {
                        url.to_string()
                    } else {
                        title.to_string()
                    },
                    url: url.to_string(),
                    timestamp: Utc::now(),
                    visit_count: 1,
                },
            );
        }
        if self.history.len() > 5000 {
            self.history.truncate(5000);
        }
        self.history_revision = self.history_revision.wrapping_add(1);
        self.persist_history();
    }

    pub fn history(&self) -> &[HistoryItem] {
        &self.history
    }

    pub fn revisions(&self) -> (u64, u64) {
        (self.history_revision, self.bookmark_revision)
    }

    pub fn suggest(&self, query: &str, limit: usize) -> Vec<Suggestion> {
        SuggestionIndex::new(self.history.clone(), self.bookmarks.clone()).search(query, limit)
    }

    pub fn refresh_history(&mut self) {
        if !self.incognito {
            self.history = read_json(&self.history_path).unwrap_or_default();
            self.history_revision = self.history_revision.wrapping_add(1);
        }
    }

    pub fn refresh_bookmarks(&mut self) {
        if let Some(bookmarks) = read_json(&self.bookmarks_path) {
            self.bookmarks = bookmarks;
            self.bookmark_revision = self.bookmark_revision.wrapping_add(1);
        }
    }

    pub fn clear_history(&mut self) -> std::io::Result<()> {
        if self.incognito {
            return Ok(());
        }
        let _lock = lock_for(&self.history_path)?;
        write_json(&self.history_path, &Vec::<HistoryItem>::new())?;
        self.history.clear();
        self.history_revision = self.history_revision.wrapping_add(1);
        Ok(())
    }

    pub fn bookmarks(&self) -> &[BookmarkItem] {
        &self.bookmarks
    }

    pub fn is_bookmarked(&self, url: &str) -> bool {
        self.bookmarks.iter().any(|b| b.url == url)
    }

    pub fn remove_bookmark(&mut self, url: &str) -> std::io::Result<()> {
        let _lock = lock_for(&self.bookmarks_path)?;
        if !reload_for_update(&self.bookmarks_path, &mut self.bookmarks) {
            return Err(std::io::Error::other("Could not read bookmarks"));
        }
        self.bookmark_revision = self.bookmark_revision.wrapping_add(1);
        let mut updated = self.bookmarks.clone();
        updated.retain(|bookmark| bookmark.url != url);
        if updated.len() != self.bookmarks.len() {
            write_json(&self.bookmarks_path, &updated)?;
            self.bookmarks = updated;
        }
        Ok(())
    }

    pub fn toggle_bookmark(&mut self, title: &str, url: &str) -> bool {
        if !is_web_url(url) {
            return false;
        }
        let Ok(_lock) = lock_for(&self.bookmarks_path) else {
            return false;
        };
        if !reload_for_update(&self.bookmarks_path, &mut self.bookmarks) {
            return false;
        }
        self.bookmark_revision = self.bookmark_revision.wrapping_add(1);
        if let Some(pos) = self.bookmarks.iter().position(|b| b.url == url) {
            self.bookmarks.remove(pos);
            self.persist_bookmarks();
            false
        } else {
            self.bookmarks.push(BookmarkItem {
                id: Uuid::new_v4(),
                title: if title.is_empty() {
                    url.to_string()
                } else {
                    title.to_string()
                },
                url: url.to_string(),
            });
            self.persist_bookmarks();
            true
        }
    }

    fn persist_history(&self) {
        if let Err(error) = write_json(&self.history_path, &self.history) {
            eprintln!("SwiftFox history write failed: {error}");
        }
    }

    fn persist_bookmarks(&self) {
        if let Err(error) = write_json(&self.bookmarks_path, &self.bookmarks) {
            eprintln!("SwiftFox bookmark write failed: {error}");
        }
    }
}

fn is_web_url(url: &str) -> bool {
    url.starts_with("http://") || url.starts_with("https://")
}

pub type Suggestion = (String, String, &'static str);

struct IndexedEntry {
    item: Suggestion,
    title: String,
    address: String,
    host: String,
    weight: i32,
}

impl IndexedEntry {
    fn new(title: String, url: String, kind: &'static str, weight: i32) -> Option<Self> {
        if !is_web_url(&url) {
            return None;
        }
        let address = url.to_lowercase();
        let host = address
            .split_once("://")
            .map(|(_, s)| s)
            .unwrap_or(&address)
            .split(['/', '?', '#'])
            .next()
            .unwrap_or_default()
            .trim_start_matches("www.")
            .to_owned();
        Some(Self {
            title: title.to_lowercase(),
            address,
            host,
            item: (title, url, kind),
            weight,
        })
    }

    fn score(&self, query: &str) -> Option<i32> {
        let title = self.title.contains(query);
        let address = self.address.contains(query);
        if !title && !address && !self.host.contains(query) {
            return None;
        }
        Some(
            10 + self.weight
                + if self.host.starts_with(query) || self.title.starts_with(query) {
                    50
                } else {
                    0
                }
                + if address { 20 } else { 0 }
                + if title { 15 } else { 0 },
        )
    }
}

pub struct SuggestionIndex(Vec<IndexedEntry>);

impl SuggestionIndex {
    pub fn new(history: Vec<HistoryItem>, bookmarks: Vec<BookmarkItem>) -> Self {
        let entries = bookmarks
            .into_iter()
            .filter_map(|item| IndexedEntry::new(item.title, item.url, "bookmark", 30))
            .chain(history.into_iter().filter_map(|item| {
                IndexedEntry::new(
                    item.title,
                    item.url,
                    "history",
                    item.visit_count.min(40) as i32,
                )
            }))
            .collect();
        Self(entries)
    }

    pub fn search(&self, query: &str, limit: usize) -> Vec<Suggestion> {
        let query = query.trim().to_lowercase();
        if query.is_empty() || limit == 0 {
            return Vec::new();
        }
        let mut best: Vec<(i32, &Suggestion)> = Vec::with_capacity(limit.min(self.0.len()));
        for entry in &self.0 {
            let Some(score) = entry.score(&query) else {
                continue;
            };
            if let Some(index) = best.iter().position(|(_, row)| row.1 == entry.item.1) {
                if score <= best[index].0 {
                    continue;
                }
                best.remove(index);
            }
            let index = best.partition_point(|(other, row)| {
                *other > score || (*other == score && row.1 < entry.item.1)
            });
            if index >= limit {
                continue;
            }
            if best.len() == limit {
                best.pop();
            }
            best.insert(index, (score, &entry.item));
        }
        best.into_iter().map(|(_, entry)| entry.clone()).collect()
    }
}

fn reload_for_update<T: for<'de> Deserialize<'de>>(
    path: &std::path::Path,
    current: &mut T,
) -> bool {
    match File::open(path) {
        Ok(file) => match serde_json::from_reader(std::io::BufReader::new(file)) {
            Ok(data) => {
                *current = data;
                true
            }
            Err(error) => {
                eprintln!("SwiftFox profile read failed: {error}");
                false
            }
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => true,
        Err(error) => {
            eprintln!("SwiftFox profile read failed: {error}");
            false
        }
    }
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &PathBuf) -> Option<T> {
    let data = fs::read_to_string(path).ok()?;
    serde_json::from_str(&data).ok()
}

pub(crate) fn lock_for(path: &std::path::Path) -> std::io::Result<File> {
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path.with_extension("lock"))?;
    lock.lock()?;
    Ok(lock)
}

pub(crate) fn write_json<T: Serialize>(path: &PathBuf, value: &T) -> std::io::Result<()> {
    let temporary = path.with_extension(format!("{}.tmp", Uuid::new_v4()));
    let result = (|| {
        let file = File::create(&temporary)?;
        let mut writer = std::io::BufWriter::new(file);
        serde_json::to_writer(&mut writer, value)?;
        std::io::Write::flush(&mut writer)?;
        drop(writer);
        fs::rename(&temporary, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_profile(test: impl FnOnce(PathBuf)) {
        let path = std::env::temp_dir().join(format!("swiftfox-test-{}", Uuid::new_v4()));
        fs::create_dir(&path).unwrap();
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(path.clone());
        test(path);
    }

    #[test]
    fn suggestions_rank_unique_urls_and_limit_results() {
        with_profile(|dir| {
            let mut store = Store::open_at(dir, false);
            let url = "https://needle.test/docs";
            store.toggle_bookmark("Needle", url);
            store.add_history("Needle Docs", url);
            for i in 0..12 {
                store.add_history("Needle", &format!("https://needle-{i:02}.test"));
            }

            let results =
                SuggestionIndex::new(store.history().to_vec(), store.bookmarks().to_vec())
                    .search("  NEEDLE  ", 8);
            assert_eq!(results.len(), 8);
            assert_eq!(results[0], ("Needle".into(), url.into(), "bookmark"));
            assert_eq!(results.iter().filter(|row| row.1 == url).count(), 1);
            assert_eq!(results[1].1, "https://needle-00.test");
        });
    }

    #[test]
    fn windows_preserve_history_and_cleared_entries_stay_cleared() {
        with_profile(|profile| {
            let mut first = Store::open_at(profile.clone(), false);
            let mut second = Store::open_at(profile.clone(), false);
            first.add_history("First", "https://first.test");
            second.add_history("Second", "https://second.test");
            first.refresh_history();
            assert_eq!(first.history().len(), 2);
            first.clear_history().unwrap();
            second.add_history("Third", "https://third.test");
            let reopened = Store::open_at(profile, false);
            assert_eq!(reopened.history().len(), 1);
            assert_eq!(reopened.history()[0].url, "https://third.test");
        });
    }

    #[test]
    fn window_updates_bookmarks_without_overwriting_other_window() {
        with_profile(|profile| {
            let mut first = Store::open_at(profile.clone(), false);
            let mut second = Store::open_at(profile.clone(), false);
            assert!(first.toggle_bookmark("First", "https://first.test"));
            assert!(second.toggle_bookmark("Second", "https://second.test"));
            let reopened = Store::open_at(profile, false);
            assert!(reopened.is_bookmarked("https://first.test"));
            assert!(reopened.is_bookmarked("https://second.test"));
        });
    }

    #[test]
    fn removing_a_bookmark_persists_and_is_idempotent() {
        with_profile(|profile| {
            let mut first = Store::open_at(profile.clone(), false);
            let url = first.bookmarks()[0].url.clone();
            let mut second = Store::open_at(profile.clone(), false);
            second.toggle_bookmark("Keep", "https://keep.test");
            first.remove_bookmark(&url).unwrap();
            second.remove_bookmark(&url).unwrap();
            let reopened = Store::open_at(profile, false);
            assert!(!reopened.is_bookmarked(&url));
            assert!(reopened.is_bookmarked("https://keep.test"));
        });
    }

    #[test]
    fn incognito_does_not_create_history_and_cannot_clear_normal_history() {
        with_profile(|profile| {
            let mut private = Store::open_at(profile.clone(), true);
            private.add_history("Private", "https://private.test");
            assert!(!profile.join("history.json").exists());
            let mut normal = Store::open_at(profile.clone(), false);
            normal.add_history("Normal", "https://normal.test");
            private.clear_history().unwrap();
            assert_eq!(Store::open_at(profile, false).history().len(), 1);
        });
    }
}
