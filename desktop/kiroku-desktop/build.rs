use std::process::Command;

fn git_cmd(args: &[&str]) -> Option<String> {
    Command::new("git")
        .args(args)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn main() {
    let ver = env!("CARGO_PKG_VERSION");
    let sha = git_cmd(&["rev-parse", "--short=7", "HEAD"]).unwrap_or_else(|| "unknown".into());
    let branch =
        git_cmd(&["rev-parse", "--abbrev-ref", "HEAD"]).unwrap_or_else(|| "detached".into());
    let dirty = git_cmd(&["status", "--porcelain"]).is_some();
    let is_release = std::env::var("KIROKU_OFFICIAL_RELEASE").is_ok();

    let (title, detail) = if is_release && !dirty {
        (format!("KIROKU v{ver}"), String::new())
    } else {
        let dirty_mark = if dirty { "*" } else { "" };
        (
            format!("KIROKU-DEV v{ver}"),
            format!("{branch} @ {sha}{dirty_mark}"),
        )
    };

    if let Some(git_dir) = git_cmd(&["rev-parse", "--git-dir"]) {
        let head_path = std::path::Path::new(&git_dir).join("HEAD");
        println!("cargo:rerun-if-changed={}", head_path.display());
        if let Ok(head_contents) = std::fs::read_to_string(&head_path)
            && let Some(ref_name) = head_contents.trim().strip_prefix("ref: ")
        {
            let common_dir = git_cmd(&["rev-parse", "--git-common-dir"]).unwrap_or(git_dir);
            let ref_path = std::path::Path::new(&common_dir).join(ref_name);
            println!("cargo:rerun-if-changed={}", ref_path.display());
            let packed = std::path::Path::new(&common_dir).join("packed-refs");
            if packed.exists() {
                println!("cargo:rerun-if-changed={}", packed.display());
            }
        }
    }
    println!("cargo:rustc-env=KIROKU_BUILD_TITLE={title}");
    println!("cargo:rustc-env=KIROKU_BUILD_DETAIL={detail}");
    println!("cargo:rerun-if-env-changed=KIROKU_OFFICIAL_RELEASE");
    tauri_build::build()
}
