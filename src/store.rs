//! Loads and saves the app's own JSON files: the settings and the board's data.
//!
//! A file that does not parse (a bad hand edit, or a field that a later
//! version changed) must not become empty data: the next save would then
//! overwrite the user's file with nothing. So the file moves to
//! `<name>.bad-<time>` next to it, the app starts with the defaults, and the
//! snapshot tells the user where the old file is.

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// What could not be read since the app started, for the user.
static PROBLEMS: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// The file's data, or the defaults when the file is missing or empty. A
/// file that does not parse is kept as `<name>.bad-<time>`.
pub fn load_json<T: DeserializeOwned + Default>(path: &Path) -> T {
    match read(path) {
        Ok(v) => v,
        Err(problem) => {
            crate::debug::error("store", &problem);
            PROBLEMS.lock().unwrap().push(problem);
            T::default()
        }
    }
}

fn read<T: DeserializeOwned + Default>(path: &Path) -> Result<T, String> {
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(T::default()),
        Err(e) => return Err(format!("Prompt Factory could not read {} ({e}). It started without it.", path.display())),
    };
    if text.trim().is_empty() {
        return Ok(T::default());
    }
    serde_json::from_str(&text).map_err(|e| {
        let bad = bad_path(path);
        match std::fs::rename(path, &bad) {
            Ok(()) => format!(
                "{name} has an error ({e}), so Prompt Factory started without it. The old file is {}. Correct it and put it back while the app is closed.",
                bad.display()
            ),
            Err(m) => format!("{name} has an error ({e}), and Prompt Factory could not keep a copy ({m}). It started without it."),
        }
    })
}

/// `<name>.bad-<time>` next to `path`, a new name each time.
fn bad_path(path: &Path) -> PathBuf {
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let mut bad = path.with_file_name(format!("{name}.bad-{stamp}"));
    let mut n = 2;
    while bad.exists() {
        bad = path.with_file_name(format!("{name}.bad-{stamp}-{n}"));
        n += 1;
    }
    bad
}

/// The files that could not be read since the app started.
pub fn problems() -> Vec<String> {
    PROBLEMS.lock().unwrap().clone()
}

/// Saves the value as JSON through a temp file. A failed save is ignored: the
/// data stays in memory, and the next save writes it.
pub fn save_json<T: Serialize + ?Sized>(path: &Path, value: &T) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(text) = serde_json::to_string_pretty(value) {
        let _ = write_atomic(path, text.as_bytes());
    }
}

fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    // A temp name for each write: two saves at the same time must not share one.
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = path.with_extension(format!("tmp{}-{n}", std::process::id()));
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// The items of a JSON array. Nothing when the value is not an array.
pub fn json_list(v: &Value) -> std::slice::Iter<'_, Value> {
    v.as_array().map(|a| a.iter()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("pf-store-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_missing_or_empty_file_gives_the_defaults() {
        let d = dir("missing");
        let v: BTreeMap<String, u32> = read(&d.join("none.json")).unwrap();
        assert!(v.is_empty());
        std::fs::write(d.join("empty.json"), "  \n").unwrap();
        let v: BTreeMap<String, u32> = read(&d.join("empty.json")).unwrap();
        assert!(v.is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_good_file_loads() {
        let d = dir("good");
        let p = d.join("data.json");
        std::fs::write(&p, r#"{"a": 1}"#).unwrap();
        let v: BTreeMap<String, u32> = read(&p).unwrap();
        assert_eq!(v["a"], 1);
        assert!(p.exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_bad_file_is_kept_and_not_overwritten() {
        let d = dir("bad");
        let p = d.join("config.json");
        std::fs::write(&p, r#"{"boards": [ {"#).unwrap();
        let problem = read::<BTreeMap<String, u32>>(&p).unwrap_err();
        assert!(!p.exists(), "the bad file moves away, so a save cannot overwrite it");
        let kept: Vec<_> = std::fs::read_dir(&d).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().to_string()).collect();
        assert_eq!(kept.len(), 1);
        assert!(kept[0].starts_with("config.json.bad-"));
        assert_eq!(std::fs::read_to_string(d.join(&kept[0])).unwrap(), r#"{"boards": [ {"#);
        assert!(problem.contains("config.json has an error") && problem.contains(&kept[0]));
        // A second bad file in the same second gets its own name.
        std::fs::write(&p, "x").unwrap();
        read::<BTreeMap<String, u32>>(&p).unwrap_err();
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 2);
        let _ = std::fs::remove_dir_all(&d);
    }
}
