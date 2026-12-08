//! Themes are JSON files in folders, not part of the app, so a new theme is
//! a new file. Prompt Factory reads three folders, in this order; the first file
//! with an id wins:
//!
//! 1. The user's folder: `~/.config/handoff/themes` (Settings → App → Appearance
//!    opens it).
//! 2. Prompt Factory's themes: `~/.local/share/handoff/themes`. `scripts/install.sh`
//!    copies them there from the repository's `themes` folder. A development
//!    build also reads the repository's folder.
//! 3. T3 Code's custom themes: `~/.t3/userdata/themes`.
//!
//! The id of a theme is its file name without `.json`. See `themes/README.md`
//! for the format.

use serde::Serialize;
use serde_json::Value;
use std::path::{Path, PathBuf};

/// A theme file that is larger than this is not read.
const MAX_BYTES: u64 = 512 * 1024;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeFile {
    pub id: String,
    pub name: String,
    /// `user`, `handoff` or `t3`.
    pub source: String,
    pub path: String,
    /// The file's JSON. Null when the file is not a theme.
    pub data: Value,
    /// Why the file is not a theme. Empty when it is one.
    pub error: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeList {
    pub themes: Vec<ThemeFile>,
    /// Where the user puts their own themes.
    pub user_dir: String,
}

/// The user's theme folder. It follows the profile, so debug mode has its own.
pub fn user_dir() -> PathBuf {
    crate::config::app_config_dir().join("themes")
}

/// Prompt Factory's own theme folders: the installed one, and the repository's in a
/// development build.
fn stock_dirs() -> Vec<PathBuf> {
    let mut out = vec![];
    if let Some(d) = dirs::data_dir() {
        out.push(d.join("handoff").join("themes"));
    }
    if cfg!(debug_assertions) {
        out.push(Path::new(env!("CARGO_MANIFEST_DIR")).join("themes"));
    }
    out
}

/// All themes: the user's, Prompt Factory's, then T3 Code's custom ones.
pub fn list(t3_userdata: &Path) -> ThemeList {
    let user = user_dir();
    // Make the folder, so the user finds it when they open it.
    let _ = std::fs::create_dir_all(&user);
    let mut sources: Vec<(&str, PathBuf)> = vec![("user", user.clone())];
    sources.extend(stock_dirs().into_iter().map(|d| ("handoff", d)));
    sources.push(("t3", t3_userdata.join("themes")));

    let mut themes: Vec<ThemeFile> = vec![];
    for (source, dir) in sources {
        let mut found: Vec<ThemeFile> = read_dir(&dir, source)
            .into_iter()
            .filter(|t| !themes.iter().any(|x| x.id == t.id))
            .collect();
        found.sort_by_key(|t| t.name.to_lowercase());
        themes.extend(found);
    }
    ThemeList { themes, user_dir: user.to_string_lossy().into() }
}

fn read_dir(dir: &Path, source: &str) -> Vec<ThemeFile> {
    let Ok(entries) = std::fs::read_dir(dir) else { return vec![] };
    let mut out = vec![];
    for e in entries.flatten() {
        let path = e.path();
        if path.extension().and_then(|x| x.to_str()) != Some("json") {
            continue;
        }
        let Some(id) = path.file_stem().and_then(|s| s.to_str()).map(str::to_string) else { continue };
        if !safe_id(&id) {
            continue;
        }
        out.push(read_file(&path, &id, source));
    }
    out
}

/// A theme id is a file name: letters, digits, `-` and `_` only.
pub fn safe_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn read_file(path: &Path, id: &str, source: &str) -> ThemeFile {
    let mut t = ThemeFile {
        id: id.to_string(),
        name: id.to_string(),
        source: source.to_string(),
        path: path.to_string_lossy().into(),
        data: Value::Null,
        error: String::new(),
    };
    let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    if size > MAX_BYTES {
        t.error = format!("The file is larger than {} KB.", MAX_BYTES / 1024);
        return t;
    }
    let data: Value = match std::fs::read_to_string(path).map_err(|e| e.to_string()).and_then(|s| serde_json::from_str(&s).map_err(|e| e.to_string())) {
        Ok(v) => v,
        Err(e) => {
            t.error = format!("Not valid JSON: {e}");
            return t;
        }
    };
    match check(&data) {
        Ok(()) => {
            if let Some(n) = data["name"].as_str().map(str::trim).filter(|n| !n.is_empty()) {
                t.name = n.chars().take(60).collect();
            }
            t.data = data;
        }
        Err(e) => t.error = e,
    }
    t
}

/// A theme has `colors` (Prompt Factory and T3 Code built-in format), or a
/// `canvas` and an `accent` (T3 Code custom format).
fn check(v: &Value) -> Result<(), String> {
    if !v.is_object() {
        return Err("The file must hold a JSON object.".into());
    }
    let has_colors = v["colors"].is_object();
    let has_seed = v["canvas"].is_string() && v["accent"].is_string();
    if !has_colors && !has_seed {
        return Err("A theme needs \"colors\", or \"canvas\" and \"accent\".".into());
    }
    if let Some(a) = v["appearance"].as_str()
        && a != "light"
        && a != "dark"
    {
        return Err("\"appearance\" must be \"light\" or \"dark\".".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn ids_are_file_names() {
        assert!(safe_id("ember"));
        assert!(safe_id("my_theme-2"));
        assert!(!safe_id("../x"));
        assert!(!safe_id("a b"));
        assert!(!safe_id(""));
    }

    #[test]
    fn a_theme_needs_colors_or_a_seed() {
        assert!(check(&json!({ "colors": { "canvas": "#000" } })).is_ok());
        assert!(check(&json!({ "canvas": "#000", "accent": "#fff" })).is_ok());
        assert!(check(&json!({ "name": "x" })).is_err());
        assert!(check(&json!({ "colors": {}, "appearance": "blue" })).is_err());
        assert!(check(&json!([1])).is_err());
    }

    #[test]
    fn the_stock_themes_are_valid() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("themes");
        let found = read_dir(&dir, "handoff");
        assert!(found.len() >= 6, "found {}", found.len());
        for t in found {
            assert!(t.error.is_empty(), "{}: {}", t.id, t.error);
            assert!(t.data["variants"]["dark"].is_object(), "{} has no dark variant", t.id);
        }
    }
}
