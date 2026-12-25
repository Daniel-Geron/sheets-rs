//! Paths, OAuth client credentials, user settings and the cached file list.

use crate::model::FileInfo;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

fn appdata() -> PathBuf {
    std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."))
}

pub fn data_dir() -> PathBuf {
    let dir = appdata().join("sheets-rs");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

#[derive(Clone)]
pub struct ClientCreds {
    pub id: String,
    pub secret: String,
}

fn client_in(dir: &std::path::Path) -> Option<ClientCreds> {
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let name = entry.file_name().to_string_lossy().to_lowercase();
        if name.starts_with("client_secret") && name.ends_with(".json")
            && let Some(c) = std::fs::read_to_string(entry.path()).ok().and_then(|s| parse_client(&s)) {
                return Some(c);
            }
    }
    None
}

/// Looks for OAuth client credentials, in order:
/// 1. `SHEETS_CLIENT_ID` / `SHEETS_CLIENT_SECRET` environment variables
/// 2. any `client_secret*.json` (as downloaded from Google Cloud Console) in `%APPDATA%\sheets-rs`
/// 3. the one already set up for the Calendar app (`%APPDATA%\gcal-rs`), since one Cloud
///    project can serve both apps
pub fn load_client() -> Option<ClientCreds> {
    if let (Ok(id), Ok(secret)) = (std::env::var("SHEETS_CLIENT_ID"), std::env::var("SHEETS_CLIENT_SECRET"))
        && !id.is_empty() {
            return Some(ClientCreds { id, secret });
        }
    client_in(&data_dir()).or_else(|| client_in(&appdata().join("gcal-rs")))
}

fn parse_client(s: &str) -> Option<ClientCreds> {
    let v: serde_json::Value = serde_json::from_str(s.trim_start_matches('\u{feff}')).ok()?;
    let o = v.get("installed").or_else(|| v.get("web")).unwrap_or(&v);
    Some(ClientCreds {
        id: o.get("client_id")?.as_str()?.to_string(),
        secret: o.get("client_secret").and_then(|x| x.as_str()).unwrap_or("").to_string(),
    })
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub enum ThemePref {
    System,
    Light,
    Dark,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub enum HomeSort {
    Recent,
    Name,
}

/// What the app shows when it starts (a link on the command line always wins).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, Debug, Default)]
pub enum StartWith {
    #[default]
    Home,
    Last,
    /// (spreadsheet id, title)
    Book(String, String),
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: ThemePref,
    /// 1.0 = 100 %
    pub zoom: f32,
    pub home_sort: HomeSort,
    pub show_formulas: bool,
    /// Show columns and rows at least as big as their text needs (display only, not saved to Google).
    pub auto_fit: bool,
    /// Hide the formula bar (View → Show → Formula bar).
    pub hide_formula_bar: bool,
    /// Lines of text the formula bar shows.
    pub bar_lines: u8,
    /// Which totals of the selection the bottom bar shows: sum, avg, min, max, count, nums.
    pub stats: Vec<String>,
    /// Colors picked with "Custom" in the color menus, newest first (0xRRGGBB).
    pub custom_colors: Vec<u32>,
    /// Where the window was when the app last closed.
    pub window: Option<crate::backend::Placement>,
    /// Download the pictures of =IMAGE() cells from the web.
    pub web_images: bool,
    /// Ask GitHub once a day whether a newer version has been released.
    pub check_updates: bool,
    /// When that was last done (Unix seconds).
    pub update_checked: u64,
    /// Reload the open sheet every N seconds to show other people's edits (0 = off).
    pub auto_refresh_secs: u32,
    /// Older setting, replaced by `start` (kept so old settings files still load).
    #[serde(skip_serializing)]
    pub reopen_last: bool,
    pub start: StartWith,
    pub last_book: Option<String>,
    pub last_sheet: Option<i64>,
    /// Last tab viewed in each spreadsheet: spreadsheet id -> (tab id, tab title).
    /// The title lets a spreadsheet's cells be requested before its tab list arrives.
    pub tabs: std::collections::HashMap<String, (i64, String)>,
    /// Permissions granted at the last sign-in (empty = just the basic ones).
    pub scopes: Vec<String>,
    /// Apps Script project connected to each spreadsheet: spreadsheet id -> script id.
    pub scripts: std::collections::HashMap<String, String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: ThemePref::System,
            zoom: 1.0,
            home_sort: HomeSort::Recent,
            show_formulas: false,
            auto_fit: true,
            hide_formula_bar: false,
            bar_lines: 1,
            stats: vec!["sum".into(), "avg".into(), "count".into()],
            custom_colors: vec![],
            window: None,
            web_images: true,
            check_updates: true,
            update_checked: 0,
            auto_refresh_secs: 30,
            reopen_last: false,
            start: StartWith::Home,
            last_book: None,
            last_sheet: None,
            tabs: Default::default(),
            scopes: vec![],
            scripts: Default::default(),
        }
    }
}

impl Settings {
    fn path() -> PathBuf {
        data_dir().join("settings.json")
    }
    pub fn load() -> Self {
        let mut s: Self = std::fs::read_to_string(Self::path())
            .ok()
            .and_then(|s| serde_json::from_str(s.trim_start_matches('\u{feff}')).ok())
            .unwrap_or_default();
        if s.reopen_last && s.start == StartWith::Home {
            s.start = StartWith::Last;
        }
        s.reopen_last = false;
        s
    }
    pub fn save(&self) {
        if let Ok(s) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(Self::path(), s);
        }
    }
}

/// The last file list, so the home screen shows something instantly on launch.
pub fn load_files() -> Vec<FileInfo> {
    std::fs::read_to_string(data_dir().join("files.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save_files(files: &[FileInfo]) {
    if let Ok(s) = serde_json::to_string(files) {
        let _ = std::fs::write(data_dir().join("files.json"), s);
    }
}

pub fn delete_files() {
    let _ = std::fs::remove_file(data_dir().join("files.json"));
}
