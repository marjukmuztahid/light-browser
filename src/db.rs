use std::collections::HashSet;
use std::path::Path;
use std::sync::mpsc::{self, Sender, SyncSender};
use std::thread::{self, JoinHandle};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

pub const DEFAULT_PROFILE_ID: i64 = 1;
pub const DEFAULT_WORKSPACE_ID: i64 = 1;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProfileRow {
    pub id: i64,
    pub name: String,
    pub webview_profile: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WorkspaceRow {
    pub id: i64,
    pub name: String,
    pub profile_id: i64,
    pub position: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PermissionRow {
    pub id: i64,
    pub profile_id: i64,
    pub origin: String,
    pub kind: String,
    pub decision: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SavedTabRow {
    pub url: String,
    pub title: String,
    pub favicon_url: String,
    pub pinned: bool,
    pub is_active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BookmarkRow {
    pub id: i64,
    pub profile_id: i64,
    pub workspace_id: i64,
    pub parent_id: Option<i64>,
    pub is_folder: bool,
    pub title: String,
    pub url: String,
    pub favicon_url: String,
    pub position: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SpeedDialRow {
    pub id: i64,
    pub workspace_id: i64,
    pub title: String,
    pub url: String,
    pub position: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WorkspaceAppearance {
    pub workspace_id: i64,
    pub wallpaper_file: String,
    pub wallpaper_dim: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryRow {
    pub id: i64,
    pub profile_id: i64,
    pub url: String,
    pub title: String,
    pub visited_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadRow {
    pub id: i64,
    pub profile_id: i64,
    pub url: String,
    pub file_name: String,
    pub file_path: String,
    pub received_bytes: i64,
    pub total_bytes: i64,
    pub state: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SuggestionRow {
    pub title: String,
    pub url: String,
    pub source: &'static str,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    pub search_engine: String,
    pub custom_search_url: String,
    pub theme: String,
    pub adblock_enabled: bool,
    pub focus_mode_enabled: bool,
    pub sleeping_tabs_enabled: bool,
    pub show_bookmarks_bar: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            search_engine: "google".to_string(),
            custom_search_url: String::new(),
            theme: "system".to_string(),
            adblock_enabled: true,
            focus_mode_enabled: false,
            sleeping_tabs_enabled: true,
            show_bookmarks_bar: true,
        }
    }
}

impl AppSettings {
    pub fn search_template(&self) -> &str {
        match self.search_engine.as_str() {
            "duckduckgo" => "https://duckduckgo.com/?q={}",
            "bing" => "https://www.bing.com/search?q={}",
            "brave" => "https://search.brave.com/search?q={}",
            "custom" if self.custom_search_url.contains("{}") => self.custom_search_url.as_str(),
            _ => crate::tabs::DEFAULT_SEARCH_URL,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportedNode {
    Folder {
        title: String,
        children: Vec<ImportedNode>,
    },
    Bookmark {
        title: String,
        url: String,
    },
}

enum DbWrite {
    ReplaceSessionTabs {
        profile_id: i64,
        workspace_id: i64,
        tabs: Vec<SavedTabRow>,
    },
    AddBookmark {
        profile_id: i64,
        workspace_id: i64,
        parent_id: Option<i64>,
        is_folder: bool,
        title: String,
        url: String,
        favicon_url: String,
        reply: SyncSender<Result<i64, String>>,
    },
    RenameBookmark {
        id: i64,
        title: String,
        reply: SyncSender<Result<(), String>>,
    },
    UpdateBookmark {
        id: i64,
        parent_id: Option<i64>,
        title: String,
        reply: SyncSender<Result<(), String>>,
    },
    DeleteBookmark {
        id: i64,
        reply: SyncSender<Result<(), String>>,
    },
    ImportBookmarks {
        profile_id: i64,
        workspace_id: i64,
        nodes: Vec<ImportedNode>,
        reply: SyncSender<Result<usize, String>>,
    },
    RecordHistory {
        profile_id: i64,
        url: String,
        title: String,
        visited_at: i64,
    },
    UpdateHistoryTitle {
        profile_id: i64,
        url: String,
        title: String,
    },
    DeleteHistoryEntry {
        id: i64,
        reply: SyncSender<Result<(), String>>,
    },
    DeleteHistoryRange {
        profile_id: i64,
        start_ts: Option<i64>,
        end_ts: Option<i64>,
        reply: SyncSender<Result<(), String>>,
    },
    InsertDownload {
        profile_id: i64,
        url: String,
        file_name: String,
        file_path: String,
        total_bytes: i64,
        created_at: i64,
        reply: SyncSender<Result<i64, String>>,
    },
    UpdateDownloadProgress {
        id: i64,
        received_bytes: i64,
        total_bytes: i64,
        state: Option<String>,
    },
    SaveSetting {
        profile_id: i64,
        key: String,
        value: String,
        reply: Option<SyncSender<Result<(), String>>>,
    },
    CreateProfile {
        name: String,
        reply: SyncSender<Result<ProfileRow, String>>,
    },
    RenameProfile {
        id: i64,
        name: String,
        reply: SyncSender<Result<(), String>>,
    },
    DeleteProfile {
        id: i64,
        reply: SyncSender<Result<(), String>>,
    },
    SetPermission {
        profile_id: i64,
        origin: String,
        kind: String,
        decision: String,
        reply: SyncSender<Result<(), String>>,
    },
    DeletePermission {
        profile_id: i64,
        origin: String,
        kind: String,
        reply: SyncSender<Result<(), String>>,
    },
    SetAdblockSiteDisabled {
        host: String,
        disabled: bool,
        reply: SyncSender<Result<(), String>>,
    },
    CreateWorkspace {
        name: String,
        profile_id: i64,
        reply: SyncSender<Result<WorkspaceRow, String>>,
    },
    RenameWorkspace {
        id: i64,
        name: String,
        reply: SyncSender<Result<(), String>>,
    },
    SetWorkspaceProfile {
        id: i64,
        profile_id: i64,
        reply: SyncSender<Result<(), String>>,
    },
    DeleteWorkspace {
        id: i64,
        reply: SyncSender<Result<(), String>>,
    },
    AddSpeedDial {
        workspace_id: i64,
        title: String,
        url: String,
        reply: SyncSender<Result<SpeedDialRow, String>>,
    },
    UpdateSpeedDial {
        id: i64,
        title: String,
        url: String,
        reply: SyncSender<Result<(), String>>,
    },
    DeleteSpeedDial {
        id: i64,
        reply: SyncSender<Result<(), String>>,
    },
    SetWorkspaceWallpaper {
        workspace_id: Option<i64>,
        wallpaper_file: String,
        reply: SyncSender<Result<(), String>>,
    },
    SetWorkspaceWallpaperDim {
        workspace_id: Option<i64>,
        dim: u8,
        reply: SyncSender<Result<(), String>>,
    },
    Flush(SyncSender<()>),
    Shutdown,
}

pub struct Db {
    reader: Connection,
    writer_tx: Sender<DbWrite>,
    writer_handle: Option<JoinHandle<()>>,
}

impl Db {
    pub fn open(path: &Path) -> Result<Self, String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create database directory: {e}"))?;
        }

        let writer_conn = Connection::open(path)
            .map_err(|e| format!("Failed to open SQLite writer connection: {e}"))?;
        configure_connection(&writer_conn)?;
        init_schema(&writer_conn)?;

        let reader = Connection::open(path)
            .map_err(|e| format!("Failed to open SQLite reader connection: {e}"))?;
        configure_connection(&reader)?;

        let (writer_tx, writer_rx) = mpsc::channel::<DbWrite>();
        let handle = thread::Builder::new()
            .name("db-writer".to_string())
            .spawn(move || writer_loop(writer_conn, writer_rx))
            .map_err(|e| format!("Failed to spawn DB writer thread: {e}"))?;

        Ok(Self {
            reader,
            writer_tx,
            writer_handle: Some(handle),
        })
    }

    pub fn flush(&self) {
        let (tx, rx) = mpsc::sync_channel(1);
        if self.writer_tx.send(DbWrite::Flush(tx)).is_ok() {
            let _ = rx.recv();
        }
    }

    pub fn shutdown(&mut self) {
        let _ = self.writer_tx.send(DbWrite::Shutdown);
        if let Some(handle) = self.writer_handle.take() {
            let _ = handle.join();
        }
    }

    // ---- Session Tabs ----

    pub fn replace_session_tabs(&self, profile_id: i64, workspace_id: i64, tabs: Vec<SavedTabRow>) {
        let _ = self.writer_tx.send(DbWrite::ReplaceSessionTabs {
            profile_id,
            workspace_id,
            tabs,
        });
    }

    pub fn load_session_tabs(&self, workspace_id: i64) -> Vec<SavedTabRow> {
        let Ok(mut stmt) = self.reader.prepare(
            "SELECT url, title, favicon_url, pinned, is_active
             FROM tabs
             WHERE workspace_id = ?1
             ORDER BY position ASC",
        ) else {
            return Vec::new();
        };

        let Ok(rows) = stmt.query_map(params![workspace_id], |row| {
            Ok(SavedTabRow {
                url: row.get(0)?,
                title: row.get(1)?,
                favicon_url: row.get(2)?,
                pinned: row.get::<_, i64>(3)? != 0,
                is_active: row.get::<_, i64>(4)? != 0,
            })
        }) else {
            return Vec::new();
        };

        rows.filter_map(Result::ok).collect()
    }

    // ---- Bookmarks ----

    pub fn list_bookmarks(
        &self,
        profile_id: i64,
        workspace_id: i64,
        query: Option<&str>,
    ) -> Vec<BookmarkRow> {
        let q = query.map(str::trim).unwrap_or("");
        if q.is_empty() {
            let Ok(mut stmt) = self.reader.prepare(
                "SELECT id, profile_id, workspace_id, parent_id, is_folder, title, url, favicon_url, position
                 FROM bookmarks
                 WHERE profile_id = ?1 AND workspace_id = ?2
                 ORDER BY is_folder DESC, position ASC, id ASC",
            ) else {
                return Vec::new();
            };
            let Ok(rows) = stmt.query_map(params![profile_id, workspace_id], map_bookmark_row)
            else {
                return Vec::new();
            };
            return rows.filter_map(Result::ok).collect();
        }

        let pattern = like_pattern(q);
        let Ok(mut stmt) = self.reader.prepare(
            "SELECT id, profile_id, workspace_id, parent_id, is_folder, title, url, favicon_url, position
             FROM bookmarks
             WHERE profile_id = ?1 AND workspace_id = ?2
               AND (title LIKE ?3 ESCAPE '\\' OR url LIKE ?3 ESCAPE '\\')
             ORDER BY is_folder DESC, position ASC, id ASC",
        ) else {
            return Vec::new();
        };
        let Ok(rows) =
            stmt.query_map(params![profile_id, workspace_id, pattern], map_bookmark_row)
        else {
            return Vec::new();
        };
        rows.filter_map(Result::ok).collect()
    }

    pub fn list_bookmarks_bar(&self, profile_id: i64, workspace_id: i64) -> Vec<BookmarkRow> {
        let Ok(mut stmt) = self.reader.prepare(
            "SELECT id, profile_id, workspace_id, parent_id, is_folder, title, url, favicon_url, position
             FROM bookmarks
             WHERE profile_id = ?1 AND workspace_id = ?2 AND is_folder = 0 AND parent_id IS NULL
             ORDER BY position ASC, id ASC",
        ) else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map(params![profile_id, workspace_id], map_bookmark_row) else {
            return Vec::new();
        };
        rows.filter_map(Result::ok).collect()
    }

    pub fn list_bookmark_folders(&self, profile_id: i64, workspace_id: i64) -> Vec<BookmarkRow> {
        let Ok(mut stmt) = self.reader.prepare(
            "SELECT id, profile_id, workspace_id, parent_id, is_folder, title, url, favicon_url, position
             FROM bookmarks
             WHERE profile_id = ?1 AND workspace_id = ?2 AND is_folder = 1
             ORDER BY title COLLATE NOCASE ASC, id ASC",
        ) else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map(params![profile_id, workspace_id], map_bookmark_row) else {
            return Vec::new();
        };
        rows.filter_map(Result::ok).collect()
    }

    pub fn find_bookmark_by_url(
        &self,
        profile_id: i64,
        workspace_id: i64,
        url: &str,
    ) -> Option<BookmarkRow> {
        self.reader
            .query_row(
                "SELECT id, profile_id, workspace_id, parent_id, is_folder, title, url, favicon_url, position
                 FROM bookmarks
                 WHERE profile_id = ?1 AND workspace_id = ?2 AND is_folder = 0 AND url = ?3
                 LIMIT 1",
                params![profile_id, workspace_id, url],
                map_bookmark_row,
            )
            .optional()
            .ok()
            .flatten()
    }

    pub fn get_bookmark(&self, id: i64) -> Option<BookmarkRow> {
        self.reader
            .query_row(
                "SELECT id, profile_id, workspace_id, parent_id, is_folder, title, url, favicon_url, position
                 FROM bookmarks
                 WHERE id = ?1",
                params![id],
                map_bookmark_row,
            )
            .optional()
            .ok()
            .flatten()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn add_bookmark(
        &self,
        profile_id: i64,
        workspace_id: i64,
        parent_id: Option<i64>,
        is_folder: bool,
        title: String,
        url: String,
        favicon_url: String,
    ) -> Result<i64, String> {
        let (tx, rx) = mpsc::sync_channel(1);
        self.writer_tx
            .send(DbWrite::AddBookmark {
                profile_id,
                workspace_id,
                parent_id,
                is_folder,
                title,
                url,
                favicon_url,
                reply: tx,
            })
            .map_err(|e| format!("DB writer channel closed: {e}"))?;
        rx.recv()
            .map_err(|e| format!("DB writer failed to reply: {e}"))?
    }

    pub fn rename_bookmark(&self, id: i64, title: String) -> Result<(), String> {
        let (tx, rx) = mpsc::sync_channel(1);
        self.writer_tx
            .send(DbWrite::RenameBookmark {
                id,
                title,
                reply: tx,
            })
            .map_err(|e| format!("DB writer channel closed: {e}"))?;
        rx.recv()
            .map_err(|e| format!("DB writer failed to reply: {e}"))?
    }

    pub fn update_bookmark(
        &self,
        id: i64,
        parent_id: Option<i64>,
        title: String,
    ) -> Result<(), String> {
        let (tx, rx) = mpsc::sync_channel(1);
        self.writer_tx
            .send(DbWrite::UpdateBookmark {
                id,
                parent_id,
                title,
                reply: tx,
            })
            .map_err(|e| format!("DB writer channel closed: {e}"))?;
        rx.recv()
            .map_err(|e| format!("DB writer failed to reply: {e}"))?
    }

    pub fn delete_bookmark_recursive(&self, id: i64) -> Result<(), String> {
        let (tx, rx) = mpsc::sync_channel(1);
        self.writer_tx
            .send(DbWrite::DeleteBookmark { id, reply: tx })
            .map_err(|e| format!("DB writer channel closed: {e}"))?;
        rx.recv()
            .map_err(|e| format!("DB writer failed to reply: {e}"))?
    }

    pub fn import_bookmarks_html(
        &self,
        profile_id: i64,
        workspace_id: i64,
        html: &str,
    ) -> Result<usize, String> {
        let nodes = parse_netscape_bookmarks_html(html);
        let (tx, rx) = mpsc::sync_channel(1);
        self.writer_tx
            .send(DbWrite::ImportBookmarks {
                profile_id,
                workspace_id,
                nodes,
                reply: tx,
            })
            .map_err(|e| format!("DB writer channel closed: {e}"))?;
        rx.recv()
            .map_err(|e| format!("DB writer failed to reply: {e}"))?
    }

    // ---- History ----

    pub fn record_history_visit(&self, profile_id: i64, url: String, title: String) {
        let _ = self.writer_tx.send(DbWrite::RecordHistory {
            profile_id,
            url,
            title,
            visited_at: unix_now(),
        });
    }

    pub fn update_latest_history_title(&self, profile_id: i64, url: String, title: String) {
        let _ = self.writer_tx.send(DbWrite::UpdateHistoryTitle {
            profile_id,
            url,
            title,
        });
    }

    pub fn query_history(&self, profile_id: i64, search: &str, limit: usize) -> Vec<HistoryRow> {
        let q = search.trim();
        let limit = limit as i64;
        if q.is_empty() {
            let Ok(mut stmt) = self.reader.prepare(
                "SELECT id, profile_id, url, title, visited_at
                 FROM history
                 WHERE profile_id = ?1
                 ORDER BY visited_at DESC, id DESC
                 LIMIT ?2",
            ) else {
                return Vec::new();
            };
            let Ok(rows) = stmt.query_map(params![profile_id, limit], map_history_row) else {
                return Vec::new();
            };
            return rows.filter_map(Result::ok).collect();
        }

        let pattern = like_pattern(q);
        let Ok(mut stmt) = self.reader.prepare(
            "SELECT id, profile_id, url, title, visited_at
             FROM history
             WHERE profile_id = ?1
               AND (title LIKE ?2 ESCAPE '\\' OR url LIKE ?2 ESCAPE '\\')
             ORDER BY visited_at DESC, id DESC
             LIMIT ?3",
        ) else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map(params![profile_id, pattern, limit], map_history_row) else {
            return Vec::new();
        };
        rows.filter_map(Result::ok).collect()
    }

    pub fn delete_history_entry(&self, id: i64) -> Result<(), String> {
        let (tx, rx) = mpsc::sync_channel(1);
        self.writer_tx
            .send(DbWrite::DeleteHistoryEntry { id, reply: tx })
            .map_err(|e| format!("DB writer channel closed: {e}"))?;
        rx.recv()
            .map_err(|e| format!("DB writer failed to reply: {e}"))?
    }

    pub fn delete_history_range(
        &self,
        profile_id: i64,
        start_ts: Option<i64>,
        end_ts: Option<i64>,
    ) -> Result<(), String> {
        let (tx, rx) = mpsc::sync_channel(1);
        self.writer_tx
            .send(DbWrite::DeleteHistoryRange {
                profile_id,
                start_ts,
                end_ts,
                reply: tx,
            })
            .map_err(|e| format!("DB writer channel closed: {e}"))?;
        rx.recv()
            .map_err(|e| format!("DB writer failed to reply: {e}"))?
    }

    // ---- Omnibox Suggestions ----

    pub fn query_suggestions(
        &self,
        profile_id: i64,
        query: &str,
        limit: usize,
    ) -> Vec<SuggestionRow> {
        let q = query.trim();
        if q.is_empty() || limit == 0 {
            return Vec::new();
        }

        let pattern = like_pattern(q);
        let mut results = Vec::with_capacity(limit);
        let mut seen = HashSet::new();

        if let Ok(mut stmt) = self.reader.prepare(
            "SELECT title, url
             FROM bookmarks
             WHERE profile_id = ?1 AND is_folder = 0
               AND (title LIKE ?2 ESCAPE '\\' OR url LIKE ?2 ESCAPE '\\')
             ORDER BY id DESC
             LIMIT ?3",
        ) {
            if let Ok(rows) = stmt.query_map(params![profile_id, &pattern, limit as i64], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            }) {
                for (title, url) in rows.flatten() {
                    if seen.insert(url.clone()) {
                        results.push(SuggestionRow {
                            title,
                            url,
                            source: "bookmark",
                        });
                        if results.len() >= limit {
                            return results;
                        }
                    }
                }
            }
        }

        let remaining = (limit.saturating_sub(results.len()) * 3).max(limit) as i64;
        if let Ok(mut stmt) = self.reader.prepare(
            "SELECT title, url
             FROM history
             WHERE profile_id = ?1
               AND (title LIKE ?2 ESCAPE '\\' OR url LIKE ?2 ESCAPE '\\')
             ORDER BY visited_at DESC, id DESC
             LIMIT ?3",
        ) {
            if let Ok(rows) = stmt.query_map(params![profile_id, &pattern, remaining], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            }) {
                for (title, url) in rows.flatten() {
                    if seen.insert(url.clone()) {
                        results.push(SuggestionRow {
                            title,
                            url,
                            source: "history",
                        });
                        if results.len() >= limit {
                            break;
                        }
                    }
                }
            }
        }

        results
    }

    // ---- Downloads ----

    pub fn insert_download(
        &self,
        profile_id: i64,
        url: String,
        file_name: String,
        file_path: String,
        total_bytes: i64,
    ) -> Result<i64, String> {
        let (tx, rx) = mpsc::sync_channel(1);
        self.writer_tx
            .send(DbWrite::InsertDownload {
                profile_id,
                url,
                file_name,
                file_path,
                total_bytes,
                created_at: unix_now(),
                reply: tx,
            })
            .map_err(|e| format!("DB writer channel closed: {e}"))?;
        rx.recv()
            .map_err(|e| format!("DB writer failed to reply: {e}"))?
    }

    pub fn update_download_progress(
        &self,
        id: i64,
        received_bytes: i64,
        total_bytes: i64,
        state: Option<String>,
    ) {
        let _ = self.writer_tx.send(DbWrite::UpdateDownloadProgress {
            id,
            received_bytes,
            total_bytes,
            state,
        });
    }

    pub fn list_downloads(&self, profile_id: i64, limit: usize) -> Vec<DownloadRow> {
        let Ok(mut stmt) = self.reader.prepare(
            "SELECT id, profile_id, url, file_name, file_path, received_bytes, total_bytes, state, created_at
             FROM downloads
             WHERE profile_id = ?1
             ORDER BY created_at DESC, id DESC
             LIMIT ?2",
        ) else {
            return Vec::new();
        };

        let Ok(rows) = stmt.query_map(params![profile_id, limit as i64], |r| {
            Ok(DownloadRow {
                id: r.get(0)?,
                profile_id: r.get(1)?,
                url: r.get(2)?,
                file_name: r.get(3)?,
                file_path: r.get(4)?,
                received_bytes: r.get(5)?,
                total_bytes: r.get(6)?,
                state: r.get(7)?,
                created_at: r.get(8)?,
            })
        }) else {
            return Vec::new();
        };

        rows.filter_map(Result::ok).collect()
    }

    // ---- Settings ----

    pub fn load_settings(&self) -> AppSettings {
        let mut s = AppSettings::default();
        let Ok(mut stmt) = self
            .reader
            .prepare("SELECT key, value FROM settings WHERE profile_id = 0")
        else {
            return s;
        };
        let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        else {
            return s;
        };

        for (k, v) in rows.flatten() {
            match k.as_str() {
                "search_engine" => s.search_engine = v,
                "custom_search_url" => s.custom_search_url = v,
                "theme" => s.theme = v,
                "adblock_enabled" => s.adblock_enabled = v == "true",
                "focus_mode_enabled" => s.focus_mode_enabled = v == "true",
                "sleeping_tabs_enabled" => s.sleeping_tabs_enabled = v == "true",
                "show_bookmarks_bar" => s.show_bookmarks_bar = v == "true",
                _ => {}
            }
        }
        s
    }

    pub fn get_setting(&self, profile_id: i64, key: &str) -> Option<String> {
        self.reader
            .query_row(
                "SELECT value FROM settings WHERE profile_id = ?1 AND key = ?2",
                params![profile_id, key],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()
    }

    pub fn save_setting_sync(&self, profile_id: i64, key: &str, value: &str) -> Result<(), String> {
        let (tx, rx) = mpsc::sync_channel(1);
        self.writer_tx
            .send(DbWrite::SaveSetting {
                profile_id,
                key: key.to_string(),
                value: value.to_string(),
                reply: Some(tx),
            })
            .map_err(|e| format!("DB writer channel closed: {e}"))?;
        rx.recv()
            .map_err(|e| format!("DB writer failed to reply: {e}"))?
    }

    // ---- Profiles ----

    pub fn list_profiles(&self) -> Vec<ProfileRow> {
        let Ok(mut stmt) = self
            .reader
            .prepare("SELECT id, name, webview_profile FROM profiles ORDER BY id ASC")
        else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map([], |r| {
            Ok(ProfileRow {
                id: r.get(0)?,
                name: r.get(1)?,
                webview_profile: r.get(2)?,
            })
        }) else {
            return Vec::new();
        };
        rows.filter_map(Result::ok).collect()
    }

    pub fn get_profile(&self, id: i64) -> Option<ProfileRow> {
        self.reader
            .query_row(
                "SELECT id, name, webview_profile FROM profiles WHERE id = ?1",
                params![id],
                |r| {
                    Ok(ProfileRow {
                        id: r.get(0)?,
                        name: r.get(1)?,
                        webview_profile: r.get(2)?,
                    })
                },
            )
            .optional()
            .ok()
            .flatten()
    }

    pub fn create_profile(&self, name: String) -> Result<ProfileRow, String> {
        let (tx, rx) = mpsc::sync_channel(1);
        self.writer_tx
            .send(DbWrite::CreateProfile { name, reply: tx })
            .map_err(|e| format!("DB writer channel closed: {e}"))?;
        rx.recv()
            .map_err(|e| format!("DB writer failed to reply: {e}"))?
    }

    pub fn rename_profile(&self, id: i64, name: String) -> Result<(), String> {
        let (tx, rx) = mpsc::sync_channel(1);
        self.writer_tx
            .send(DbWrite::RenameProfile {
                id,
                name,
                reply: tx,
            })
            .map_err(|e| format!("DB writer channel closed: {e}"))?;
        rx.recv()
            .map_err(|e| format!("DB writer failed to reply: {e}"))?
    }

    pub fn delete_profile(&self, id: i64) -> Result<(), String> {
        let (tx, rx) = mpsc::sync_channel(1);
        self.writer_tx
            .send(DbWrite::DeleteProfile { id, reply: tx })
            .map_err(|e| format!("DB writer channel closed: {e}"))?;
        rx.recv()
            .map_err(|e| format!("DB writer failed to reply: {e}"))?
    }

    // ---- Site Permissions ----

    pub fn get_permission(&self, profile_id: i64, origin: &str, kind: &str) -> Option<String> {
        self.reader
            .query_row(
                "SELECT decision FROM permissions WHERE profile_id = ?1 AND origin = ?2 AND kind = ?3",
                params![profile_id, origin, kind],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()
    }

    pub fn list_permissions(&self, profile_id: i64) -> Vec<PermissionRow> {
        let Ok(mut stmt) = self.reader.prepare(
            "SELECT id, profile_id, origin, kind, decision
             FROM permissions
             WHERE profile_id = ?1
             ORDER BY origin ASC, kind ASC",
        ) else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map(params![profile_id], |r| {
            Ok(PermissionRow {
                id: r.get(0)?,
                profile_id: r.get(1)?,
                origin: r.get(2)?,
                kind: r.get(3)?,
                decision: r.get(4)?,
            })
        }) else {
            return Vec::new();
        };
        rows.filter_map(Result::ok).collect()
    }

    pub fn set_permission(
        &self,
        profile_id: i64,
        origin: String,
        kind: String,
        decision: String,
    ) -> Result<(), String> {
        let (tx, rx) = mpsc::sync_channel(1);
        self.writer_tx
            .send(DbWrite::SetPermission {
                profile_id,
                origin,
                kind,
                decision,
                reply: tx,
            })
            .map_err(|e| format!("DB writer channel closed: {e}"))?;
        rx.recv()
            .map_err(|e| format!("DB writer failed to reply: {e}"))?
    }

    pub fn delete_permission(
        &self,
        profile_id: i64,
        origin: String,
        kind: String,
    ) -> Result<(), String> {
        let (tx, rx) = mpsc::sync_channel(1);
        self.writer_tx
            .send(DbWrite::DeletePermission {
                profile_id,
                origin,
                kind,
                reply: tx,
            })
            .map_err(|e| format!("DB writer channel closed: {e}"))?;
        rx.recv()
            .map_err(|e| format!("DB writer failed to reply: {e}"))?
    }

    // ---- Ad Blocker Whitelist ----

    pub fn list_adblock_whitelist(&self) -> HashSet<String> {
        let Ok(mut stmt) = self
            .reader
            .prepare("SELECT host FROM adblock_whitelist")
        else {
            return HashSet::new();
        };
        let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) else {
            return HashSet::new();
        };
        rows.filter_map(Result::ok).collect()
    }

    pub fn set_adblock_site_disabled(&self, host: String, disabled: bool) -> Result<(), String> {
        let (tx, rx) = mpsc::sync_channel(1);
        self.writer_tx
            .send(DbWrite::SetAdblockSiteDisabled {
                host,
                disabled,
                reply: tx,
            })
            .map_err(|e| format!("DB writer channel closed: {e}"))?;
        rx.recv()
            .map_err(|e| format!("DB writer failed to reply: {e}"))?
    }

    // ---- Smart Workspaces ----

    pub fn list_workspaces(&self) -> Vec<WorkspaceRow> {
        let Ok(mut stmt) = self.reader.prepare(
            "SELECT id, name, profile_id, position FROM workspaces ORDER BY position ASC, id ASC",
        ) else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map([], |r| {
            Ok(WorkspaceRow {
                id: r.get(0)?,
                name: r.get(1)?,
                profile_id: r.get(2)?,
                position: r.get(3)?,
            })
        }) else {
            return Vec::new();
        };
        rows.filter_map(Result::ok).collect()
    }

    pub fn get_workspace(&self, id: i64) -> Option<WorkspaceRow> {
        self.reader
            .query_row(
                "SELECT id, name, profile_id, position FROM workspaces WHERE id = ?1",
                params![id],
                |r| {
                    Ok(WorkspaceRow {
                        id: r.get(0)?,
                        name: r.get(1)?,
                        profile_id: r.get(2)?,
                        position: r.get(3)?,
                    })
                },
            )
            .optional()
            .ok()
            .flatten()
    }

    pub fn create_workspace(&self, name: String, profile_id: i64) -> Result<WorkspaceRow, String> {
        let (tx, rx) = mpsc::sync_channel(1);
        self.writer_tx
            .send(DbWrite::CreateWorkspace {
                name,
                profile_id,
                reply: tx,
            })
            .map_err(|e| format!("DB writer channel closed: {e}"))?;
        rx.recv()
            .map_err(|e| format!("DB writer failed to reply: {e}"))?
    }

    pub fn rename_workspace(&self, id: i64, name: String) -> Result<(), String> {
        let (tx, rx) = mpsc::sync_channel(1);
        self.writer_tx
            .send(DbWrite::RenameWorkspace {
                id,
                name,
                reply: tx,
            })
            .map_err(|e| format!("DB writer channel closed: {e}"))?;
        rx.recv()
            .map_err(|e| format!("DB writer failed to reply: {e}"))?
    }

    pub fn set_workspace_profile(&self, id: i64, profile_id: i64) -> Result<(), String> {
        let (tx, rx) = mpsc::sync_channel(1);
        self.writer_tx
            .send(DbWrite::SetWorkspaceProfile {
                id,
                profile_id,
                reply: tx,
            })
            .map_err(|e| format!("DB writer channel closed: {e}"))?;
        rx.recv()
            .map_err(|e| format!("DB writer failed to reply: {e}"))?
    }

    pub fn delete_workspace(&self, id: i64) -> Result<(), String> {
        let (tx, rx) = mpsc::sync_channel(1);
        self.writer_tx
            .send(DbWrite::DeleteWorkspace { id, reply: tx })
            .map_err(|e| format!("DB writer channel closed: {e}"))?;
        rx.recv()
            .map_err(|e| format!("DB writer failed to reply: {e}"))?
    }

    // ---- Homescreen Speed Dials & Wallpaper Appearance ----

    pub fn list_speed_dials(&self, workspace_id: i64) -> Vec<SpeedDialRow> {
        let Ok(mut stmt) = self.reader.prepare(
            "SELECT id, workspace_id, title, url, position
             FROM speed_dials
             WHERE workspace_id = ?1
             ORDER BY position ASC, id ASC",
        ) else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map(params![workspace_id], |r| {
            Ok(SpeedDialRow {
                id: r.get(0)?,
                workspace_id: r.get(1)?,
                title: r.get(2)?,
                url: r.get(3)?,
                position: r.get(4)?,
            })
        }) else {
            return Vec::new();
        };
        rows.filter_map(Result::ok).collect()
    }

    pub fn add_speed_dial(
        &self,
        workspace_id: i64,
        title: String,
        url: String,
    ) -> Result<SpeedDialRow, String> {
        let (tx, rx) = mpsc::sync_channel(1);
        self.writer_tx
            .send(DbWrite::AddSpeedDial {
                workspace_id,
                title,
                url,
                reply: tx,
            })
            .map_err(|e| format!("DB writer channel closed: {e}"))?;
        rx.recv()
            .map_err(|e| format!("DB writer failed to reply: {e}"))?
    }

    pub fn update_speed_dial(&self, id: i64, title: String, url: String) -> Result<(), String> {
        let (tx, rx) = mpsc::sync_channel(1);
        self.writer_tx
            .send(DbWrite::UpdateSpeedDial {
                id,
                title,
                url,
                reply: tx,
            })
            .map_err(|e| format!("DB writer channel closed: {e}"))?;
        rx.recv()
            .map_err(|e| format!("DB writer failed to reply: {e}"))?
    }

    pub fn delete_speed_dial(&self, id: i64) -> Result<(), String> {
        let (tx, rx) = mpsc::sync_channel(1);
        self.writer_tx
            .send(DbWrite::DeleteSpeedDial { id, reply: tx })
            .map_err(|e| format!("DB writer channel closed: {e}"))?;
        rx.recv()
            .map_err(|e| format!("DB writer failed to reply: {e}"))?
    }

    pub fn get_workspace_appearance(&self, workspace_id: i64) -> WorkspaceAppearance {
        self.reader
            .query_row(
                "SELECT workspace_id, wallpaper_file, wallpaper_dim
                 FROM workspace_appearance
                 WHERE workspace_id = ?1",
                params![workspace_id],
                |r| {
                    let dim: i64 = r.get(2)?;
                    Ok(WorkspaceAppearance {
                        workspace_id: r.get(0)?,
                        wallpaper_file: r.get(1)?,
                        wallpaper_dim: dim.clamp(0, 70) as u8,
                    })
                },
            )
            .optional()
            .ok()
            .flatten()
            .unwrap_or(WorkspaceAppearance {
                workspace_id,
                wallpaper_file: String::new(),
                wallpaper_dim: 35,
            })
    }

    pub fn set_workspace_wallpaper(
        &self,
        workspace_id: Option<i64>,
        wallpaper_file: String,
    ) -> Result<(), String> {
        let (tx, rx) = mpsc::sync_channel(1);
        self.writer_tx
            .send(DbWrite::SetWorkspaceWallpaper {
                workspace_id,
                wallpaper_file,
                reply: tx,
            })
            .map_err(|e| format!("DB writer channel closed: {e}"))?;
        rx.recv()
            .map_err(|e| format!("DB writer failed to reply: {e}"))?
    }

    pub fn set_workspace_wallpaper_dim(
        &self,
        workspace_id: Option<i64>,
        dim: u8,
    ) -> Result<(), String> {
        let (tx, rx) = mpsc::sync_channel(1);
        self.writer_tx
            .send(DbWrite::SetWorkspaceWallpaperDim {
                workspace_id,
                dim: dim.min(70),
                reply: tx,
            })
            .map_err(|e| format!("DB writer channel closed: {e}"))?;
        rx.recv()
            .map_err(|e| format!("DB writer failed to reply: {e}"))?
    }

    pub fn list_referenced_wallpapers(&self) -> HashSet<String> {
        let Ok(mut stmt) = self
            .reader
            .prepare("SELECT wallpaper_file FROM workspace_appearance WHERE wallpaper_file != ''")
        else {
            return HashSet::new();
        };
        let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) else {
            return HashSet::new();
        };
        rows.filter_map(Result::ok).collect()
    }
}

impl Drop for Db {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn configure_connection(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         PRAGMA foreign_keys = ON;
         PRAGMA busy_timeout = 3000;",
    )
    .map_err(|e| format!("Failed to configure SQLite pragmas: {e}"))
}

fn init_schema(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS profiles (
            id INTEGER PRIMARY KEY,
            name TEXT NOT NULL UNIQUE,
            webview_profile TEXT NOT NULL UNIQUE,
            created_at INTEGER NOT NULL
        );

        CREATE TABLE IF NOT EXISTS workspaces (
            id INTEGER PRIMARY KEY,
            name TEXT NOT NULL,
            profile_id INTEGER NOT NULL REFERENCES profiles(id),
            position INTEGER NOT NULL,
            created_at INTEGER NOT NULL
        );

        CREATE TABLE IF NOT EXISTS tabs (
            id INTEGER PRIMARY KEY,
            profile_id INTEGER NOT NULL,
            workspace_id INTEGER NOT NULL,
            url TEXT NOT NULL,
            title TEXT NOT NULL,
            favicon_url TEXT NOT NULL,
            pinned INTEGER NOT NULL,
            is_active INTEGER NOT NULL,
            position INTEGER NOT NULL
        );

        CREATE TABLE IF NOT EXISTS bookmarks (
            id INTEGER PRIMARY KEY,
            profile_id INTEGER NOT NULL,
            workspace_id INTEGER NOT NULL DEFAULT 1,
            parent_id INTEGER,
            is_folder INTEGER NOT NULL,
            title TEXT NOT NULL,
            url TEXT NOT NULL,
            favicon_url TEXT NOT NULL DEFAULT '',
            position INTEGER NOT NULL,
            created_at INTEGER NOT NULL
        );

        CREATE TABLE IF NOT EXISTS history (
            id INTEGER PRIMARY KEY,
            profile_id INTEGER NOT NULL,
            url TEXT NOT NULL,
            title TEXT NOT NULL,
            visited_at INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_history_profile_time
            ON history(profile_id, visited_at DESC);
        CREATE INDEX IF NOT EXISTS idx_history_profile_url
            ON history(profile_id, url);

        CREATE TABLE IF NOT EXISTS downloads (
            id INTEGER PRIMARY KEY,
            profile_id INTEGER NOT NULL,
            url TEXT NOT NULL,
            file_name TEXT NOT NULL,
            file_path TEXT NOT NULL,
            received_bytes INTEGER NOT NULL,
            total_bytes INTEGER NOT NULL,
            state TEXT NOT NULL,
            created_at INTEGER NOT NULL
        );

        CREATE TABLE IF NOT EXISTS permissions (
            id INTEGER PRIMARY KEY,
            profile_id INTEGER NOT NULL,
            origin TEXT NOT NULL,
            kind TEXT NOT NULL,
            decision TEXT NOT NULL,
            updated_at INTEGER NOT NULL,
            UNIQUE(profile_id, origin, kind)
        );

        CREATE TABLE IF NOT EXISTS settings (
            profile_id INTEGER NOT NULL,
            key TEXT NOT NULL,
            value TEXT NOT NULL,
            PRIMARY KEY(profile_id, key)
        );

        CREATE TABLE IF NOT EXISTS adblock_whitelist (
            host TEXT PRIMARY KEY,
            created_at INTEGER NOT NULL
        );

        CREATE TABLE IF NOT EXISTS speed_dials (
            id INTEGER PRIMARY KEY,
            workspace_id INTEGER NOT NULL,
            title TEXT NOT NULL,
            url TEXT NOT NULL,
            position INTEGER NOT NULL
        );

        CREATE TABLE IF NOT EXISTS workspace_appearance (
            workspace_id INTEGER PRIMARY KEY,
            wallpaper_file TEXT NOT NULL DEFAULT '',
            wallpaper_dim INTEGER NOT NULL DEFAULT 35
        );",
    )
    .map_err(|e| format!("Failed to initialize SQLite schema: {e}"))?;

    // Migrate pre-existing bookmarks tables safely.
    let bm_cols: HashSet<String> = conn
        .prepare("PRAGMA table_info(bookmarks)")
        .and_then(|mut s| {
            let rows = s.query_map([], |r| r.get::<_, String>(1))?;
            Ok(rows.filter_map(Result::ok).collect())
        })
        .unwrap_or_default();
    if !bm_cols.contains("workspace_id") {
        let _ = conn.execute(
            "ALTER TABLE bookmarks ADD COLUMN workspace_id INTEGER NOT NULL DEFAULT 1",
            [],
        );
    }
    if !bm_cols.contains("favicon_url") {
        let _ = conn.execute(
            "ALTER TABLE bookmarks ADD COLUMN favicon_url TEXT NOT NULL DEFAULT ''",
            [],
        );
    }

    let now = unix_now();
    conn.execute(
        "INSERT OR IGNORE INTO profiles (id, name, webview_profile, created_at)
         VALUES (?1, 'Default', 'default', ?2)",
        params![DEFAULT_PROFILE_ID, now],
    )
    .map_err(|e| format!("Failed to seed default profile: {e}"))?;

    // Seed Smart Workspaces: Study, Work, Coding, Personal (preserving any existing rows).
    let seeded_flag: Option<String> = conn
        .query_row(
            "SELECT value FROM settings WHERE profile_id = 0 AND key = 'default_workspaces_seeded'",
            [],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten();

    if seeded_flag.is_none() {
        let defaults = [("Study", 0i64), ("Work", 1), ("Coding", 2), ("Personal", 3)];
        for (name, pos) in defaults {
            let exists: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM workspaces WHERE LOWER(name) = LOWER(?1)",
                    params![name],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            if exists == 0 {
                let _ = conn.execute(
                    "INSERT INTO workspaces (name, profile_id, position, created_at)
                     VALUES (?1, ?2, ?3, ?4)",
                    params![name, DEFAULT_PROFILE_ID, pos, now],
                );
            } else {
                let _ = conn.execute(
                    "UPDATE workspaces SET position = ?1 WHERE LOWER(name) = LOWER(?2)",
                    params![pos, name],
                );
            }
        }
        let _ = conn.execute(
            "INSERT OR REPLACE INTO settings (profile_id, key, value)
             VALUES (0, 'default_workspaces_seeded', '1')",
            [],
        );
    }

    // Seed workspace-specific starter Speed Dial shortcuts once.
    let dials_seeded: Option<String> = conn
        .query_row(
            "SELECT value FROM settings WHERE profile_id = 0 AND key = 'default_speed_dials_seeded'",
            [],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten();
    if dials_seeded.is_none() {
        let presets: &[(&str, &[(&str, &str)])] = &[
            (
                "study",
                &[
                    ("Wikipedia", "https://www.wikipedia.org/"),
                    ("Khan Academy", "https://www.khanacademy.org/"),
                    ("Google Scholar", "https://scholar.google.com/"),
                    ("arXiv", "https://arxiv.org/"),
                ],
            ),
            (
                "work",
                &[
                    ("Gmail", "https://mail.google.com/"),
                    ("Calendar", "https://calendar.google.com/"),
                    ("Drive", "https://drive.google.com/"),
                    ("Notion", "https://www.notion.so/"),
                ],
            ),
            (
                "coding",
                &[
                    ("GitHub", "https://github.com/"),
                    ("MDN Docs", "https://developer.mozilla.org/"),
                    ("Docs.rs", "https://docs.rs/"),
                    ("Stack Overflow", "https://stackoverflow.com/"),
                ],
            ),
            (
                "personal",
                &[
                    ("YouTube", "https://www.youtube.com/"),
                    ("Reddit", "https://www.reddit.com/"),
                    ("Hacker News", "https://news.ycombinator.com/"),
                    ("Maps", "https://maps.google.com/"),
                ],
            ),
        ];
        for (ws_name, items) in presets {
            let ws_id: Option<i64> = conn
                .query_row(
                    "SELECT id FROM workspaces WHERE LOWER(name) = LOWER(?1) LIMIT 1",
                    params![ws_name],
                    |r| r.get(0),
                )
                .optional()
                .ok()
                .flatten();
            if let Some(ws_id) = ws_id {
                let existing: i64 = conn
                    .query_row(
                        "SELECT COUNT(*) FROM speed_dials WHERE workspace_id = ?1",
                        params![ws_id],
                        |r| r.get(0),
                    )
                    .unwrap_or(0);
                if existing == 0 {
                    for (pos, (title, url)) in items.iter().enumerate() {
                        let _ = conn.execute(
                            "INSERT INTO speed_dials (workspace_id, title, url, position)
                             VALUES (?1, ?2, ?3, ?4)",
                            params![ws_id, title, url, pos as i64],
                        );
                    }
                }
            }
        }
        let _ = conn.execute(
            "INSERT OR REPLACE INTO settings (profile_id, key, value)
             VALUES (0, 'default_speed_dials_seeded', '1')",
            [],
        );
    }

    Ok(())
}

fn writer_loop(mut conn: Connection, rx: mpsc::Receiver<DbWrite>) {
    while let Ok(cmd) = rx.recv() {
        match cmd {
            DbWrite::ReplaceSessionTabs {
                profile_id,
                workspace_id,
                tabs,
            } => {
                if let Ok(tx) = conn.transaction() {
                    let _ = tx.execute(
                        "DELETE FROM tabs WHERE workspace_id = ?1",
                        params![workspace_id],
                    );
                    for (idx, tab) in tabs.iter().enumerate() {
                        let _ = tx.execute(
                            "INSERT INTO tabs (profile_id, workspace_id, url, title, favicon_url, pinned, is_active, position)
                             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                            params![
                                profile_id,
                                workspace_id,
                                tab.url,
                                tab.title,
                                tab.favicon_url,
                                i64::from(tab.pinned),
                                i64::from(tab.is_active),
                                idx as i64,
                            ],
                        );
                    }
                    let _ = tx.commit();
                }
            }
            DbWrite::AddBookmark {
                profile_id,
                workspace_id,
                parent_id,
                is_folder,
                title,
                url,
                favicon_url,
                reply,
            } => {
                let res = insert_bookmark_row(
                    &conn,
                    profile_id,
                    workspace_id,
                    parent_id,
                    is_folder,
                    &title,
                    &url,
                    &favicon_url,
                );
                let _ = reply.send(res);
            }
            DbWrite::RenameBookmark { id, title, reply } => {
                let res = conn
                    .execute(
                        "UPDATE bookmarks SET title = ?1 WHERE id = ?2",
                        params![title, id],
                    )
                    .map(|_| ())
                    .map_err(|e| e.to_string());
                let _ = reply.send(res);
            }
            DbWrite::UpdateBookmark {
                id,
                parent_id,
                title,
                reply,
            } => {
                let res = conn
                    .execute(
                        "UPDATE bookmarks SET parent_id = ?1, title = ?2 WHERE id = ?3",
                        params![parent_id, title, id],
                    )
                    .map(|_| ())
                    .map_err(|e| e.to_string());
                let _ = reply.send(res);
            }
            DbWrite::DeleteBookmark { id, reply } => {
                let res = delete_bookmark_tree(&mut conn, id);
                let _ = reply.send(res);
            }
            DbWrite::ImportBookmarks {
                profile_id,
                workspace_id,
                nodes,
                reply,
            } => {
                let res = import_bookmark_nodes(&mut conn, profile_id, workspace_id, &nodes);
                let _ = reply.send(res);
            }
            DbWrite::RecordHistory {
                profile_id,
                url,
                title,
                visited_at,
            } => {
                let recent_id: Option<i64> = conn
                    .query_row(
                        "SELECT id FROM history
                         WHERE profile_id = ?1 AND url = ?2 AND visited_at >= ?3
                         ORDER BY visited_at DESC LIMIT 1",
                        params![profile_id, &url, visited_at - 60],
                        |r| r.get(0),
                    )
                    .optional()
                    .ok()
                    .flatten();

                if let Some(id) = recent_id {
                    let _ = conn.execute(
                        "UPDATE history SET title = ?1, visited_at = ?2 WHERE id = ?3",
                        params![title, visited_at, id],
                    );
                } else {
                    let _ = conn.execute(
                        "INSERT INTO history (profile_id, url, title, visited_at)
                         VALUES (?1, ?2, ?3, ?4)",
                        params![profile_id, url, title, visited_at],
                    );
                }
            }
            DbWrite::UpdateHistoryTitle {
                profile_id,
                url,
                title,
            } => {
                let _ = conn.execute(
                    "UPDATE history SET title = ?1
                     WHERE id = (
                        SELECT id FROM history
                        WHERE profile_id = ?2 AND url = ?3
                        ORDER BY visited_at DESC, id DESC
                        LIMIT 1
                     )",
                    params![title, profile_id, url],
                );
            }
            DbWrite::DeleteHistoryEntry { id, reply } => {
                let res = conn
                    .execute("DELETE FROM history WHERE id = ?1", params![id])
                    .map(|_| ())
                    .map_err(|e| e.to_string());
                let _ = reply.send(res);
            }
            DbWrite::DeleteHistoryRange {
                profile_id,
                start_ts,
                end_ts,
                reply,
            } => {
                let res = match (start_ts, end_ts) {
                    (None, None) => conn.execute(
                        "DELETE FROM history WHERE profile_id = ?1",
                        params![profile_id],
                    ),
                    (Some(s), None) => conn.execute(
                        "DELETE FROM history WHERE profile_id = ?1 AND visited_at >= ?2",
                        params![profile_id, s],
                    ),
                    (None, Some(e)) => conn.execute(
                        "DELETE FROM history WHERE profile_id = ?1 AND visited_at <= ?2",
                        params![profile_id, e],
                    ),
                    (Some(s), Some(e)) => conn.execute(
                        "DELETE FROM history WHERE profile_id = ?1 AND visited_at >= ?2 AND visited_at <= ?3",
                        params![profile_id, s, e],
                    ),
                }
                .map(|_| ())
                .map_err(|e| e.to_string());
                let _ = reply.send(res);
            }
            DbWrite::InsertDownload {
                profile_id,
                url,
                file_name,
                file_path,
                total_bytes,
                created_at,
                reply,
            } => {
                let res = conn
                    .execute(
                        "INSERT INTO downloads (profile_id, url, file_name, file_path, received_bytes, total_bytes, state, created_at)
                         VALUES (?1, ?2, ?3, ?4, 0, ?5, 'in_progress', ?6)",
                        params![profile_id, url, file_name, file_path, total_bytes, created_at],
                    )
                    .map(|_| conn.last_insert_rowid())
                    .map_err(|e| e.to_string());
                let _ = reply.send(res);
            }
            DbWrite::UpdateDownloadProgress {
                id,
                received_bytes,
                total_bytes,
                state,
            } => {
                if let Some(st) = state {
                    let _ = conn.execute(
                        "UPDATE downloads SET received_bytes = ?1, total_bytes = ?2, state = ?3 WHERE id = ?4",
                        params![received_bytes, total_bytes, st, id],
                    );
                } else {
                    let _ = conn.execute(
                        "UPDATE downloads SET received_bytes = ?1, total_bytes = ?2 WHERE id = ?3",
                        params![received_bytes, total_bytes, id],
                    );
                }
            }
            DbWrite::SaveSetting {
                profile_id,
                key,
                value,
                reply,
            } => {
                let res = conn
                    .execute(
                        "INSERT INTO settings (profile_id, key, value) VALUES (?1, ?2, ?3)
                         ON CONFLICT(profile_id, key) DO UPDATE SET value = excluded.value",
                        params![profile_id, key, value],
                    )
                    .map(|_| ())
                    .map_err(|e| e.to_string());
                if let Some(tx) = reply {
                    let _ = tx.send(res);
                }
            }
            DbWrite::CreateProfile { name, reply } => {
                let trimmed = name.trim();
                let res = if trimmed.is_empty() {
                    Err("Profile name cannot be empty".to_string())
                } else {
                    let next_num: i64 = conn
                        .query_row("SELECT COALESCE(MAX(id), 0) + 1 FROM profiles", [], |r| {
                            r.get(0)
                        })
                        .unwrap_or(2);
                    let wv_name = format!("profile_{next_num}");
                    let now = unix_now();
                    conn.execute(
                        "INSERT INTO profiles (name, webview_profile, created_at) VALUES (?1, ?2, ?3)",
                        params![trimmed, &wv_name, now],
                    )
                    .map(|_| ProfileRow {
                        id: conn.last_insert_rowid(),
                        name: trimmed.to_string(),
                        webview_profile: wv_name,
                    })
                    .map_err(|e| e.to_string())
                };
                let _ = reply.send(res);
            }
            DbWrite::RenameProfile { id, name, reply } => {
                let trimmed = name.trim();
                let res = if trimmed.is_empty() {
                    Err("Profile name cannot be empty".to_string())
                } else {
                    conn.execute(
                        "UPDATE profiles SET name = ?1 WHERE id = ?2",
                        params![trimmed, id],
                    )
                    .map(|_| ())
                    .map_err(|e| e.to_string())
                };
                let _ = reply.send(res);
            }
            DbWrite::DeleteProfile { id, reply } => {
                let res = delete_profile_tx(&mut conn, id);
                let _ = reply.send(res);
            }
            DbWrite::SetPermission {
                profile_id,
                origin,
                kind,
                decision,
                reply,
            } => {
                let res = conn
                    .execute(
                        "INSERT INTO permissions (profile_id, origin, kind, decision, updated_at)
                         VALUES (?1, ?2, ?3, ?4, ?5)
                         ON CONFLICT(profile_id, origin, kind) DO UPDATE SET
                           decision = excluded.decision,
                           updated_at = excluded.updated_at",
                        params![profile_id, origin, kind, decision, unix_now()],
                    )
                    .map(|_| ())
                    .map_err(|e| e.to_string());
                let _ = reply.send(res);
            }
            DbWrite::DeletePermission {
                profile_id,
                origin,
                kind,
                reply,
            } => {
                let res = conn
                    .execute(
                        "DELETE FROM permissions WHERE profile_id = ?1 AND origin = ?2 AND kind = ?3",
                        params![profile_id, origin, kind],
                    )
                    .map(|_| ())
                    .map_err(|e| e.to_string());
                let _ = reply.send(res);
            }
            DbWrite::SetAdblockSiteDisabled {
                host,
                disabled,
                reply,
            } => {
                let norm = host.trim().to_ascii_lowercase();
                let res = if disabled {
                    conn.execute(
                        "INSERT OR IGNORE INTO adblock_whitelist (host, created_at) VALUES (?1, ?2)",
                        params![norm, unix_now()],
                    )
                } else {
                    conn.execute(
                        "DELETE FROM adblock_whitelist WHERE host = ?1",
                        params![norm],
                    )
                }
                .map(|_| ())
                .map_err(|e| e.to_string());
                let _ = reply.send(res);
            }
            DbWrite::CreateWorkspace {
                name,
                profile_id,
                reply,
            } => {
                let trimmed = name.trim();
                let res = if trimmed.is_empty() {
                    Err("Workspace name cannot be empty".to_string())
                } else {
                    let pos: i64 = conn
                        .query_row(
                            "SELECT COALESCE(MAX(position) + 1, 0) FROM workspaces",
                            [],
                            |r| r.get(0),
                        )
                        .unwrap_or(0);
                    conn.execute(
                        "INSERT INTO workspaces (name, profile_id, position, created_at)
                         VALUES (?1, ?2, ?3, ?4)",
                        params![trimmed, profile_id, pos, unix_now()],
                    )
                    .map(|_| WorkspaceRow {
                        id: conn.last_insert_rowid(),
                        name: trimmed.to_string(),
                        profile_id,
                        position: pos,
                    })
                    .map_err(|e| e.to_string())
                };
                let _ = reply.send(res);
            }
            DbWrite::RenameWorkspace { id, name, reply } => {
                let trimmed = name.trim();
                let res = if trimmed.is_empty() {
                    Err("Workspace name cannot be empty".to_string())
                } else {
                    conn.execute(
                        "UPDATE workspaces SET name = ?1 WHERE id = ?2",
                        params![trimmed, id],
                    )
                    .map(|_| ())
                    .map_err(|e| e.to_string())
                };
                let _ = reply.send(res);
            }
            DbWrite::SetWorkspaceProfile {
                id,
                profile_id,
                reply,
            } => {
                let res = conn
                    .transaction()
                    .map_err(|e| e.to_string())
                    .and_then(|tx| {
                        tx.execute(
                            "UPDATE workspaces SET profile_id = ?1 WHERE id = ?2",
                            params![profile_id, id],
                        )
                        .map_err(|e| e.to_string())?;
                        tx.execute(
                            "UPDATE tabs SET profile_id = ?1 WHERE workspace_id = ?2",
                            params![profile_id, id],
                        )
                        .map_err(|e| e.to_string())?;
                        tx.commit().map_err(|e| e.to_string())
                    });
                let _ = reply.send(res);
            }
            DbWrite::DeleteWorkspace { id, reply } => {
                let res = delete_workspace_tx(&mut conn, id);
                let _ = reply.send(res);
            }
            DbWrite::AddSpeedDial {
                workspace_id,
                title,
                url,
                reply,
            } => {
                let trimmed_t = title.trim();
                let trimmed_u = url.trim();
                let res = if trimmed_t.is_empty() || trimmed_u.is_empty() {
                    Err("Title and URL are required".to_string())
                } else {
                    let pos: i64 = conn
                        .query_row(
                            "SELECT COALESCE(MAX(position) + 1, 0) FROM speed_dials WHERE workspace_id = ?1",
                            params![workspace_id],
                            |r| r.get(0),
                        )
                        .unwrap_or(0);
                    conn.execute(
                        "INSERT INTO speed_dials (workspace_id, title, url, position)
                         VALUES (?1, ?2, ?3, ?4)",
                        params![workspace_id, trimmed_t, trimmed_u, pos],
                    )
                    .map(|_| SpeedDialRow {
                        id: conn.last_insert_rowid(),
                        workspace_id,
                        title: trimmed_t.to_string(),
                        url: trimmed_u.to_string(),
                        position: pos,
                    })
                    .map_err(|e| e.to_string())
                };
                let _ = reply.send(res);
            }
            DbWrite::UpdateSpeedDial {
                id,
                title,
                url,
                reply,
            } => {
                let trimmed_t = title.trim();
                let trimmed_u = url.trim();
                let res = if trimmed_t.is_empty() || trimmed_u.is_empty() {
                    Err("Title and URL are required".to_string())
                } else {
                    conn.execute(
                        "UPDATE speed_dials SET title = ?1, url = ?2 WHERE id = ?3",
                        params![trimmed_t, trimmed_u, id],
                    )
                    .map(|_| ())
                    .map_err(|e| e.to_string())
                };
                let _ = reply.send(res);
            }
            DbWrite::DeleteSpeedDial { id, reply } => {
                let res = conn
                    .execute("DELETE FROM speed_dials WHERE id = ?1", params![id])
                    .map(|_| ())
                    .map_err(|e| e.to_string());
                let _ = reply.send(res);
            }
            DbWrite::SetWorkspaceWallpaper {
                workspace_id,
                wallpaper_file,
                reply,
            } => {
                let res = if let Some(ws_id) = workspace_id {
                    conn.execute(
                        "INSERT INTO workspace_appearance (workspace_id, wallpaper_file, wallpaper_dim)
                         VALUES (?1, ?2, 35)
                         ON CONFLICT(workspace_id) DO UPDATE SET wallpaper_file = excluded.wallpaper_file",
                        params![ws_id, wallpaper_file],
                    )
                    .map(|_| ())
                    .map_err(|e| e.to_string())
                } else {
                    conn.transaction()
                        .map_err(|e| e.to_string())
                        .and_then(|tx| {
                            let ws_ids: Vec<i64> = tx
                                .prepare("SELECT id FROM workspaces")
                                .and_then(|mut s| {
                                    let rows = s.query_map([], |r| r.get::<_, i64>(0))?;
                                    Ok(rows.filter_map(Result::ok).collect())
                                })
                                .map_err(|e| e.to_string())?;
                            for ws_id in ws_ids {
                                tx.execute(
                                    "INSERT INTO workspace_appearance (workspace_id, wallpaper_file, wallpaper_dim)
                                     VALUES (?1, ?2, 35)
                                     ON CONFLICT(workspace_id) DO UPDATE SET wallpaper_file = excluded.wallpaper_file",
                                    params![ws_id, &wallpaper_file],
                                )
                                .map_err(|e| e.to_string())?;
                            }
                            tx.commit().map_err(|e| e.to_string())
                        })
                };
                let _ = reply.send(res);
            }
            DbWrite::SetWorkspaceWallpaperDim {
                workspace_id,
                dim,
                reply,
            } => {
                let clamped = i64::from(dim.min(70));
                let res = if let Some(ws_id) = workspace_id {
                    conn.execute(
                        "INSERT INTO workspace_appearance (workspace_id, wallpaper_file, wallpaper_dim)
                         VALUES (?1, '', ?2)
                         ON CONFLICT(workspace_id) DO UPDATE SET wallpaper_dim = excluded.wallpaper_dim",
                        params![ws_id, clamped],
                    )
                    .map(|_| ())
                    .map_err(|e| e.to_string())
                } else {
                    conn.transaction()
                        .map_err(|e| e.to_string())
                        .and_then(|tx| {
                            let ws_ids: Vec<i64> = tx
                                .prepare("SELECT id FROM workspaces")
                                .and_then(|mut s| {
                                    let rows = s.query_map([], |r| r.get::<_, i64>(0))?;
                                    Ok(rows.filter_map(Result::ok).collect())
                                })
                                .map_err(|e| e.to_string())?;
                            for ws_id in ws_ids {
                                tx.execute(
                                    "INSERT INTO workspace_appearance (workspace_id, wallpaper_file, wallpaper_dim)
                                     VALUES (?1, '', ?2)
                                     ON CONFLICT(workspace_id) DO UPDATE SET wallpaper_dim = excluded.wallpaper_dim",
                                    params![ws_id, clamped],
                                )
                                .map_err(|e| e.to_string())?;
                            }
                            tx.commit().map_err(|e| e.to_string())
                        })
                };
                let _ = reply.send(res);
            }
            DbWrite::Flush(tx) => {
                let _ = tx.send(());
            }
            DbWrite::Shutdown => break,
        }
    }
}

fn delete_workspace_tx(conn: &mut Connection, id: i64) -> Result<(), String> {
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM workspaces", [], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    if count <= 1 {
        return Err("Cannot delete the last remaining workspace".to_string());
    }
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    tx.execute("DELETE FROM tabs WHERE workspace_id = ?1", params![id])
        .map_err(|e| e.to_string())?;
    tx.execute("DELETE FROM bookmarks WHERE workspace_id = ?1", params![id])
        .map_err(|e| e.to_string())?;
    tx.execute(
        "DELETE FROM speed_dials WHERE workspace_id = ?1",
        params![id],
    )
    .map_err(|e| e.to_string())?;
    tx.execute(
        "DELETE FROM workspace_appearance WHERE workspace_id = ?1",
        params![id],
    )
    .map_err(|e| e.to_string())?;
    tx.execute("DELETE FROM workspaces WHERE id = ?1", params![id])
        .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())
}

fn delete_profile_tx(conn: &mut Connection, id: i64) -> Result<(), String> {
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM profiles", [], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    if count <= 1 {
        return Err("Cannot delete the last remaining profile".to_string());
    }
    let fallback_id: i64 = conn
        .query_row(
            "SELECT id FROM profiles WHERE id != ?1 ORDER BY id ASC LIMIT 1",
            params![id],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;

    let tx = conn.transaction().map_err(|e| e.to_string())?;
    tx.execute(
        "UPDATE workspaces SET profile_id = ?1 WHERE profile_id = ?2",
        params![fallback_id, id],
    )
    .map_err(|e| e.to_string())?;
    for table in ["tabs", "bookmarks", "history", "downloads", "permissions", "settings"] {
        let sql = format!("DELETE FROM {table} WHERE profile_id = ?1");
        tx.execute(&sql, params![id]).map_err(|e| e.to_string())?;
    }
    tx.execute("DELETE FROM profiles WHERE id = ?1", params![id])
        .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())
}

#[allow(clippy::too_many_arguments)]
fn insert_bookmark_row(
    conn: &Connection,
    profile_id: i64,
    workspace_id: i64,
    parent_id: Option<i64>,
    is_folder: bool,
    title: &str,
    url: &str,
    favicon_url: &str,
) -> Result<i64, String> {
    let next_pos: i64 = conn
        .query_row(
            "SELECT COALESCE(MAX(position) + 1, 0) FROM bookmarks WHERE profile_id = ?1 AND workspace_id = ?2 AND parent_id IS ?3",
            params![profile_id, workspace_id, parent_id],
            |r| r.get(0),
        )
        .unwrap_or(0);

    conn.execute(
        "INSERT INTO bookmarks (profile_id, workspace_id, parent_id, is_folder, title, url, favicon_url, position, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            profile_id,
            workspace_id,
            parent_id,
            i64::from(is_folder),
            title,
            url,
            favicon_url,
            next_pos,
            unix_now(),
        ],
    )
    .map(|_| conn.last_insert_rowid())
    .map_err(|e| e.to_string())
}

fn delete_bookmark_tree(conn: &mut Connection, root_id: i64) -> Result<(), String> {
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    let mut stack = vec![root_id];
    let mut to_delete = Vec::new();

    while let Some(id) = stack.pop() {
        to_delete.push(id);
        let mut stmt = tx
            .prepare("SELECT id FROM bookmarks WHERE parent_id = ?1")
            .map_err(|e| e.to_string())?;
        let children: Vec<i64> = stmt
            .query_map(params![id], |r| r.get(0))
            .map_err(|e| e.to_string())?
            .filter_map(Result::ok)
            .collect();
        stack.extend(children);
    }

    for id in to_delete {
        tx.execute("DELETE FROM bookmarks WHERE id = ?1", params![id])
            .map_err(|e| e.to_string())?;
    }
    tx.commit().map_err(|e| e.to_string())
}

fn import_bookmark_nodes(
    conn: &mut Connection,
    profile_id: i64,
    workspace_id: i64,
    nodes: &[ImportedNode],
) -> Result<usize, String> {
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    let mut imported = 0usize;

    fn insert_recursive(
        tx: &rusqlite::Transaction<'_>,
        profile_id: i64,
        workspace_id: i64,
        parent_id: Option<i64>,
        nodes: &[ImportedNode],
        imported: &mut usize,
    ) -> Result<(), String> {
        let mut pos: i64 = tx
            .query_row(
                "SELECT COALESCE(MAX(position) + 1, 0) FROM bookmarks WHERE profile_id = ?1 AND workspace_id = ?2 AND parent_id IS ?3",
                params![profile_id, workspace_id, parent_id],
                |r| r.get(0),
            )
            .unwrap_or(0);
        let now = unix_now();

        for node in nodes {
            match node {
                ImportedNode::Folder { title, children } => {
                    tx.execute(
                        "INSERT INTO bookmarks (profile_id, workspace_id, parent_id, is_folder, title, url, favicon_url, position, created_at)
                         VALUES (?1, ?2, ?3, 1, ?4, '', '', ?5, ?6)",
                        params![profile_id, workspace_id, parent_id, title, pos, now],
                    )
                    .map_err(|e| e.to_string())?;
                    pos += 1;
                    let folder_id = tx.last_insert_rowid();
                    insert_recursive(
                        tx,
                        profile_id,
                        workspace_id,
                        Some(folder_id),
                        children,
                        imported,
                    )?;
                }
                ImportedNode::Bookmark { title, url } => {
                    tx.execute(
                        "INSERT INTO bookmarks (profile_id, workspace_id, parent_id, is_folder, title, url, favicon_url, position, created_at)
                         VALUES (?1, ?2, ?3, 0, ?4, ?5, '', ?6, ?7)",
                        params![profile_id, workspace_id, parent_id, title, url, pos, now],
                    )
                    .map_err(|e| e.to_string())?;
                    pos += 1;
                    *imported += 1;
                }
            }
        }
        Ok(())
    }

    insert_recursive(&tx, profile_id, workspace_id, None, nodes, &mut imported)?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(imported)
}

fn map_bookmark_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<BookmarkRow> {
    Ok(BookmarkRow {
        id: r.get(0)?,
        profile_id: r.get(1)?,
        workspace_id: r.get(2)?,
        parent_id: r.get(3)?,
        is_folder: r.get::<_, i64>(4)? != 0,
        title: r.get(5)?,
        url: r.get(6)?,
        favicon_url: r.get(7)?,
        position: r.get(8)?,
    })
}

fn map_history_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<HistoryRow> {
    Ok(HistoryRow {
        id: r.get(0)?,
        profile_id: r.get(1)?,
        url: r.get(2)?,
        title: r.get(3)?,
        visited_at: r.get(4)?,
    })
}

fn like_pattern(raw: &str) -> String {
    let escaped = raw
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    format!("%{escaped}%")
}

pub fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Parses a standard Netscape HTML bookmarks export (`<DL>`, `<DT><H3>`, `<DT><A HREF=...>`).
/// Only imports `http://` and `https://` URLs; unsafe schemes are ignored.
pub fn parse_netscape_bookmarks_html(html: &str) -> Vec<ImportedNode> {
    let bytes = html.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;

    let mut stack: Vec<(Option<String>, Vec<ImportedNode>)> = vec![(None, Vec::new())];
    let mut pending_folder: Option<String> = None;

    while i < len {
        let Some(lt_rel) = html[i..].find('<') else {
            break;
        };
        let tag_start = i + lt_rel;
        let Some(gt_rel) = html[tag_start..].find('>') else {
            break;
        };
        let tag_end = tag_start + gt_rel;
        let tag_inner = html[tag_start + 1..tag_end].trim();
        i = tag_end + 1;

        let tag_lower = tag_inner.to_ascii_lowercase();
        if tag_lower == "dl" || tag_lower.starts_with("dl ") || tag_lower.starts_with("dl\t") {
            let folder_title = pending_folder.take();
            stack.push((folder_title, Vec::new()));
        } else if tag_lower == "/dl" {
            if stack.len() > 1 {
                if let Some((maybe_title, children)) = stack.pop() {
                    let parent = stack.last_mut().expect("root frame always exists");
                    if let Some(title) = maybe_title {
                        parent.1.push(ImportedNode::Folder { title, children });
                    } else {
                        parent.1.extend(children);
                    }
                }
            }
        } else if tag_lower == "h3" || tag_lower.starts_with("h3 ") || tag_lower.starts_with("h3\t")
        {
            if let Some(close_rel) = find_closing_tag_ci(&html[i..], "h3") {
                let raw_title = html[i..i + close_rel].trim();
                let title = decode_html_entities(raw_title);
                pending_folder = Some(if title.is_empty() {
                    "Untitled Folder".to_string()
                } else {
                    title
                });
                i += close_rel;
            }
        } else if tag_lower == "a" || tag_lower.starts_with("a ") || tag_lower.starts_with("a\t") {
            let href = extract_attr_ci(tag_inner, "href").map(|v| decode_html_entities(&v));
            let title = if let Some(close_rel) = find_closing_tag_ci(&html[i..], "a") {
                let raw = html[i..i + close_rel].trim();
                i += close_rel;
                decode_html_entities(raw)
            } else {
                String::new()
            };
            if let Some(url) = href {
                let url_trimmed = url.trim();
                let url_lower = url_trimmed.to_ascii_lowercase();
                if url_lower.starts_with("http://") || url_lower.starts_with("https://") {
                    let label = if title.is_empty() {
                        url_trimmed.to_string()
                    } else {
                        title
                    };
                    if let Some(frame) = stack.last_mut() {
                        frame.1.push(ImportedNode::Bookmark {
                            title: label,
                            url: url_trimmed.to_string(),
                        });
                    }
                }
            }
        }
    }

    while stack.len() > 1 {
        if let Some((maybe_title, children)) = stack.pop() {
            let parent = stack.last_mut().expect("root frame always exists");
            if let Some(title) = maybe_title {
                parent.1.push(ImportedNode::Folder { title, children });
            } else {
                parent.1.extend(children);
            }
        }
    }

    stack.pop().map(|(_, nodes)| nodes).unwrap_or_default()
}

fn find_closing_tag_ci(slice: &str, tag: &str) -> Option<usize> {
    let needle = format!("</{tag}");
    let lower = slice.to_ascii_lowercase();
    lower.find(&needle)
}

fn extract_attr_ci(tag_inner: &str, attr_name: &str) -> Option<String> {
    let lower = tag_inner.to_ascii_lowercase();
    let needle = format!("{attr_name}=");
    let mut search_from = 0usize;

    while let Some(pos) = lower[search_from..].find(&needle) {
        let abs = search_from + pos;
        let prev_ok = abs == 0
            || tag_inner.as_bytes()[abs - 1].is_ascii_whitespace();
        if !prev_ok {
            search_from = abs + needle.len();
            continue;
        }
        let val_start = abs + needle.len();
        let rest = tag_inner[val_start..].trim_start();
        if let Some(quoted) = rest.strip_prefix('"') {
            let end = quoted.find('"')?;
            return Some(quoted[..end].to_string());
        }
        if let Some(quoted) = rest.strip_prefix('\'') {
            let end = quoted.find('\'')?;
            return Some(quoted[..end].to_string());
        }
        let end = rest
            .find(|c: char| c.is_ascii_whitespace() || c == '>')
            .unwrap_or(rest.len());
        return Some(rest[..end].to_string());
    }
    None
}

fn decode_html_entities(input: &str) -> String {
    input
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&#x2F;", "/")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_db_path() -> std::path::PathBuf {
        let id = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "light_browser_test_{}_{}.db",
            std::process::id(),
            id
        ))
    }

    #[test]
    fn enables_wal_and_restores_session_tabs() {
        let path = temp_db_path();
        let db = Db::open(&path).unwrap();

        let mode: String = db
            .reader
            .query_row("PRAGMA journal_mode;", [], |r| r.get(0))
            .unwrap();
        assert_eq!(mode.to_ascii_lowercase(), "wal");

        let tabs = vec![
            SavedTabRow {
                url: "https://rust-lang.org/".to_string(),
                title: "Rust".to_string(),
                favicon_url: "https://rust-lang.org/favicon.ico".to_string(),
                pinned: true,
                is_active: false,
            },
            SavedTabRow {
                url: "https://example.com/".to_string(),
                title: "Example".to_string(),
                favicon_url: String::new(),
                pinned: false,
                is_active: true,
            },
        ];
        db.replace_session_tabs(DEFAULT_PROFILE_ID, DEFAULT_WORKSPACE_ID, tabs.clone());
        db.flush();

        let loaded = db.load_session_tabs(DEFAULT_WORKSPACE_ID);
        assert_eq!(loaded, tabs);

        drop(db);
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(path.with_extension("db-wal"));
        let _ = std::fs::remove_file(path.with_extension("db-shm"));
    }

    #[test]
    fn bookmarks_crud_recursive_delete_and_html_import() {
        let path = temp_db_path();
        let db = Db::open(&path).unwrap();

        let folder_id = db
            .add_bookmark(
                DEFAULT_PROFILE_ID,
                DEFAULT_WORKSPACE_ID,
                None,
                true,
                "Dev".into(),
                String::new(),
                String::new(),
            )
            .unwrap();
        let bm_id = db
            .add_bookmark(
                DEFAULT_PROFILE_ID,
                DEFAULT_WORKSPACE_ID,
                Some(folder_id),
                false,
                "Docs".into(),
                "https://docs.rs/".into(),
                "https://docs.rs/favicon.ico".into(),
            )
            .unwrap();

        assert!(db
            .find_bookmark_by_url(DEFAULT_PROFILE_ID, DEFAULT_WORKSPACE_ID, "https://docs.rs/")
            .is_some());
        db.rename_bookmark(bm_id, "Rust Docs".into()).unwrap();
        assert_eq!(
            db.list_bookmarks(DEFAULT_PROFILE_ID, DEFAULT_WORKSPACE_ID, Some("Rust"))
                .len(),
            1
        );

        db.delete_bookmark_recursive(folder_id).unwrap();
        assert!(db
            .list_bookmarks(DEFAULT_PROFILE_ID, DEFAULT_WORKSPACE_ID, None)
            .is_empty());

        let html = r#"
<!DOCTYPE NETSCAPE-Bookmark-file-1>
<DL><p>
  <DT><H3>Reading &amp; Tech</H3>
  <DL><p>
    <DT><A HREF="https://example.com/?a=1&amp;b=2">Example &lt;Site&gt;</A>
    <DT><A HREF="javascript:alert(1)">Bad Script</A>
  </DL><p>
  <DT><A HREF="https://mozilla.org/">Mozilla</A>
</DL><p>
"#;
        let count = db
            .import_bookmarks_html(DEFAULT_PROFILE_ID, DEFAULT_WORKSPACE_ID, html)
            .unwrap();
        assert_eq!(count, 2);
        let all = db.list_bookmarks(DEFAULT_PROFILE_ID, DEFAULT_WORKSPACE_ID, None);
        assert_eq!(all.len(), 3); // 1 folder + 2 bookmarks
        assert!(all.iter().any(|b| b.is_folder && b.title == "Reading & Tech"));
        assert!(all
            .iter()
            .any(|b| !b.is_folder && b.url == "https://example.com/?a=1&b=2" && b.title == "Example <Site>"));

        drop(db);
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(path.with_extension("db-wal"));
        let _ = std::fs::remove_file(path.with_extension("db-shm"));
    }

    #[test]
    fn history_downloads_settings_and_suggestions() {
        let path = temp_db_path();
        let db = Db::open(&path).unwrap();

        db.record_history_visit(
            DEFAULT_PROFILE_ID,
            "https://example.com/guide".into(),
            "Guide".into(),
        );
        db.flush();
        db.update_latest_history_title(
            DEFAULT_PROFILE_ID,
            "https://example.com/guide".into(),
            "Rust Guide".into(),
        );
        db.flush();

        let rows = db.query_history(DEFAULT_PROFILE_ID, "Rust", 10);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].title, "Rust Guide");

        let suggestions = db.query_suggestions(DEFAULT_PROFILE_ID, "guide", 5);
        assert_eq!(suggestions.len(), 1);
        assert_eq!(suggestions[0].source, "history");

        db.delete_history_entry(rows[0].id).unwrap();
        assert!(db.query_history(DEFAULT_PROFILE_ID, "", 10).is_empty());

        let dl_id = db
            .insert_download(
                DEFAULT_PROFILE_ID,
                "https://example.com/file.zip".into(),
                "file.zip".into(),
                "C:\\Downloads\\file.zip".into(),
                1000,
            )
            .unwrap();
        db.update_download_progress(dl_id, 1000, 1000, Some("completed".into()));
        db.flush();
        let dls = db.list_downloads(DEFAULT_PROFILE_ID, 10);
        assert_eq!(dls.len(), 1);
        assert_eq!(dls[0].state, "completed");

        db.save_setting_sync(0, "search_engine", "duckduckgo")
            .unwrap();
        db.save_setting_sync(0, "theme", "dark").unwrap();
        let settings = db.load_settings();
        assert_eq!(settings.search_template(), "https://duckduckgo.com/?q={}");
        assert_eq!(settings.theme, "dark");

        drop(db);
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(path.with_extension("db-wal"));
        let _ = std::fs::remove_file(path.with_extension("db-shm"));
    }

    #[test]
    fn profiles_isolation_and_permissions_crud() {
        let path = temp_db_path();
        let db = Db::open(&path).unwrap();

        assert!(db.delete_profile(DEFAULT_PROFILE_ID).is_err());

        let work = db.create_profile("Work".into()).unwrap();
        assert_eq!(work.name, "Work");
        assert!(work.webview_profile.starts_with("profile_"));
        assert_eq!(db.list_profiles().len(), 2);

        db.add_bookmark(
            DEFAULT_PROFILE_ID,
            DEFAULT_WORKSPACE_ID,
            None,
            false,
            "Personal Site".into(),
            "https://personal.test/".into(),
            String::new(),
        )
        .unwrap();
        db.add_bookmark(
            work.id,
            DEFAULT_WORKSPACE_ID,
            None,
            false,
            "Work Site".into(),
            "https://work.test/".into(),
            String::new(),
        )
        .unwrap();
        assert_eq!(
            db.list_bookmarks(DEFAULT_PROFILE_ID, DEFAULT_WORKSPACE_ID, None)
                .len(),
            1
        );
        assert_eq!(
            db.list_bookmarks(work.id, DEFAULT_WORKSPACE_ID, None).len(),
            1
        );

        db.set_permission(
            work.id,
            "https://meet.test".into(),
            "camera".into(),
            "allow".into(),
        )
        .unwrap();
        assert_eq!(
            db.get_permission(work.id, "https://meet.test", "camera")
                .as_deref(),
            Some("allow")
        );
        assert_eq!(
            db.get_permission(DEFAULT_PROFILE_ID, "https://meet.test", "camera"),
            None
        );
        db.set_permission(
            work.id,
            "https://meet.test".into(),
            "camera".into(),
            "deny".into(),
        )
        .unwrap();
        assert_eq!(
            db.get_permission(work.id, "https://meet.test", "camera")
                .as_deref(),
            Some("deny")
        );
        db.delete_permission(work.id, "https://meet.test".into(), "camera".into())
            .unwrap();
        assert!(db.list_permissions(work.id).is_empty());

        db.rename_profile(work.id, "Work 2".into()).unwrap();
        assert_eq!(db.get_profile(work.id).unwrap().name, "Work 2");
        db.delete_profile(work.id).unwrap();
        assert_eq!(db.list_profiles().len(), 1);

        db.set_adblock_site_disabled("Example.COM".into(), true)
            .unwrap();
        assert!(db.list_adblock_whitelist().contains("example.com"));
        db.set_adblock_site_disabled("example.com".into(), false)
            .unwrap();
        assert!(!db.list_adblock_whitelist().contains("example.com"));

        // Verify Smart Workspaces seeding & CRUD
        let ws = db.list_workspaces();
        let ws_names: Vec<&str> = ws.iter().map(|w| w.name.as_str()).collect();
        assert_eq!(ws_names, vec!["Study", "Work", "Coding", "Personal"]);

        let research = db.create_workspace("Research".into(), DEFAULT_PROFILE_ID).unwrap();
        db.rename_workspace(research.id, "Deep Research".into()).unwrap();
        assert_eq!(db.get_workspace(research.id).unwrap().name, "Deep Research");
        db.delete_workspace(research.id).unwrap();
        assert_eq!(db.list_workspaces().len(), 4);

        drop(db);
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(path.with_extension("db-wal"));
        let _ = std::fs::remove_file(path.with_extension("db-shm"));
    }

    #[test]
    fn workspace_bookmarks_speed_dials_and_wallpaper_persistence() {
        let path = temp_db_path();
        let db = Db::open(&path).unwrap();

        let workspaces = db.list_workspaces();
        assert!(workspaces.len() >= 4);
        let study_id = workspaces[0].id;
        let work_id = workspaces[1].id;

        // Bookmarks bar scoped per workspace
        db.add_bookmark(
            DEFAULT_PROFILE_ID,
            study_id,
            None,
            false,
            "Study Docs".into(),
            "https://study.example/".into(),
            "https://study.example/fav.ico".into(),
        )
        .unwrap();
        db.add_bookmark(
            DEFAULT_PROFILE_ID,
            work_id,
            None,
            false,
            "Work Mail".into(),
            "https://work.example/".into(),
            String::new(),
        )
        .unwrap();
        assert_eq!(db.list_bookmarks_bar(DEFAULT_PROFILE_ID, study_id).len(), 1);
        assert_eq!(
            db.list_bookmarks_bar(DEFAULT_PROFILE_ID, study_id)[0].title,
            "Study Docs"
        );
        assert_eq!(db.list_bookmarks_bar(DEFAULT_PROFILE_ID, work_id).len(), 1);
        assert_eq!(
            db.list_bookmarks_bar(DEFAULT_PROFILE_ID, work_id)[0].title,
            "Work Mail"
        );

        // Speed dials seeded per workspace + CRUD
        let study_dials = db.list_speed_dials(study_id);
        let work_dials = db.list_speed_dials(work_id);
        assert!(!study_dials.is_empty());
        assert!(!work_dials.is_empty());
        assert_ne!(study_dials[0].url, work_dials[0].url);

        let added = db
            .add_speed_dial(study_id, "Notes".into(), "https://notes.example/".into())
            .unwrap();
        db.update_speed_dial(added.id, "Study Notes".into(), "https://notes.example/s".into())
            .unwrap();
        assert!(db
            .list_speed_dials(study_id)
            .iter()
            .any(|d| d.id == added.id && d.title == "Study Notes"));
        db.delete_speed_dial(added.id).unwrap();
        assert!(!db.list_speed_dials(study_id).iter().any(|d| d.id == added.id));

        // Wallpaper persistence per workspace & apply-all
        db.set_workspace_wallpaper(Some(study_id), "wp_study.png".into())
            .unwrap();
        db.set_workspace_wallpaper_dim(Some(study_id), 50).unwrap();
        assert_eq!(
            db.get_workspace_appearance(study_id).wallpaper_file,
            "wp_study.png"
        );
        assert_eq!(db.get_workspace_appearance(study_id).wallpaper_dim, 50);
        assert_eq!(db.get_workspace_appearance(work_id).wallpaper_file, "");

        db.set_workspace_wallpaper(None, "wp_all.webp".into())
            .unwrap();
        assert_eq!(
            db.get_workspace_appearance(work_id).wallpaper_file,
            "wp_all.webp"
        );
        assert!(db.list_referenced_wallpapers().contains("wp_all.webp"));

        drop(db);
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(path.with_extension("db-wal"));
        let _ = std::fs::remove_file(path.with_extension("db-shm"));
    }
}
