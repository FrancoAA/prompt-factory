use std::process::Command;

fn git(args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn main() {
    // Build facts for Settings → About.
    let built = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    println!("cargo:rustc-env=HANDOFF_BUILT={built}");
    let commit = git(&["rev-parse", "--short=10", "HEAD"]).unwrap_or_default();
    let dirty = !commit.is_empty() && git(&["status", "--porcelain", "--untracked-files=no"]).is_some_and(|s| !s.is_empty());
    println!("cargo:rustc-env=HANDOFF_COMMIT={commit}{}", if dirty { "+changes" } else { "" });
    // Run again (new build time and commit) when the code or the git head changes.
    // A commit changes the branch ref, not .git/HEAD. Watch the ref folder too, so
    // that the first commit and every later one give a new build.
    for p in ["src", "ui", "Cargo.toml", "tauri.conf.json", ".git/HEAD", ".git/index", ".git/refs/heads", ".git/packed-refs"] {
        if std::path::Path::new(p).exists() {
            println!("cargo:rerun-if-changed={p}");
        }
    }
    tauri_build::build()
}
