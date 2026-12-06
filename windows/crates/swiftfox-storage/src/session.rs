//! Tabs to reopen at the next launch. Each SwiftFox window is its own process,
//! so each window owns one file in `sessions/` and rewrites it as tabs change.

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionTab {
    pub url: String,
    #[serde(default)]
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowSession {
    pub pid: u32,
    /// Unix milliseconds when the window closed; `None` while it is open (or crashed).
    #[serde(default)]
    pub closed_at: Option<i64>,
    #[serde(default)]
    pub active: usize,
    pub tabs: Vec<SessionTab>,
}

pub fn sessions_dir() -> PathBuf {
    let dir = crate::data_dir().join("sessions");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn read(path: &Path) -> Option<WindowSession> {
    crate::read_json(&path.to_path_buf())
}

pub fn write(path: &Path, session: &WindowSession) -> std::io::Result<()> {
    crate::write_json(&path.to_path_buf(), session)
}

pub fn list(dir: &Path) -> Vec<(PathBuf, WindowSession)> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .filter_map(|path| Some((path.clone(), read(&path)?)))
        .collect()
}

/// Windows closed within this many milliseconds of the last one are reopened together
/// (for example when Windows signs out and closes every window at once).
const CLOSED_TOGETHER_MS: i64 = 3_000;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct RestorePlan {
    /// Another regular SwiftFox window is already open: start fresh, touch nothing.
    pub live_window: bool,
    pub restore: Vec<PathBuf>,
    pub discard: Vec<PathBuf>,
}

/// Decide which saved windows to reopen. Windows that crashed (never marked
/// closed and no longer running) always come back; otherwise the most recently
/// closed window comes back, like Chrome's "continue where you left off".
pub fn plan_restore(
    sessions: &[(PathBuf, WindowSession)],
    alive: impl Fn(u32) -> bool,
) -> RestorePlan {
    if sessions
        .iter()
        .any(|(_, s)| s.closed_at.is_none() && alive(s.pid))
    {
        return RestorePlan {
            live_window: true,
            ..Default::default()
        };
    }
    let last_closed = sessions
        .iter()
        .filter(|(_, s)| !s.tabs.is_empty())
        .filter_map(|(_, s)| s.closed_at)
        .max();
    let mut plan = RestorePlan::default();
    for (path, session) in sessions {
        let keep = !session.tabs.is_empty()
            && match (session.closed_at, last_closed) {
                (None, _) => true,
                (Some(at), Some(last)) => at >= last - CLOSED_TOGETHER_MS,
                (Some(_), None) => false,
            };
        if keep {
            plan.restore.push(path.clone());
        } else {
            plan.discard.push(path.clone());
        }
    }
    plan.restore.sort();
    plan
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(pid: u32, closed_at: Option<i64>, tabs: usize) -> WindowSession {
        WindowSession {
            pid,
            closed_at,
            active: 0,
            tabs: (0..tabs)
                .map(|i| SessionTab {
                    url: format!("https://example.com/{i}"),
                    title: String::new(),
                })
                .collect(),
        }
    }

    fn files(list: Vec<WindowSession>) -> Vec<(PathBuf, WindowSession)> {
        list.into_iter()
            .enumerate()
            .map(|(i, s)| (PathBuf::from(format!("{i}.json")), s))
            .collect()
    }

    #[test]
    fn a_running_window_blocks_restore() {
        let sessions = files(vec![session(10, None, 2), session(11, Some(5), 1)]);
        let plan = plan_restore(&sessions, |pid| pid == 10);
        assert!(plan.live_window);
        assert!(plan.restore.is_empty() && plan.discard.is_empty());
    }

    #[test]
    fn the_last_closed_window_and_crashed_windows_come_back() {
        let sessions = files(vec![
            session(1, Some(1_000), 3),  // closed long ago
            session(2, Some(60_000), 2), // last closed
            session(3, Some(58_500), 1), // closed together with it
            session(4, None, 4),         // crashed
            session(5, Some(70_000), 0), // closed after its last tab: empty
        ]);
        let plan = plan_restore(&sessions, |_| false);
        assert!(!plan.live_window);
        let names = |paths: &[PathBuf]| -> Vec<String> {
            paths.iter().map(|p| p.display().to_string()).collect()
        };
        assert_eq!(names(&plan.restore), ["1.json", "2.json", "3.json"]);
        assert_eq!(names(&plan.discard), ["0.json", "4.json"]);
    }

    #[test]
    fn session_files_round_trip() {
        let dir = std::env::temp_dir().join(format!("swiftfox-session-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let saved = session(42, Some(7), 2);
        write(&dir.join("a.json"), &saved).unwrap();
        fs::write(dir.join("broken.json"), b"{").unwrap();
        let listed = list(&dir);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].1, saved);
        let _ = fs::remove_dir_all(dir);
    }
}
