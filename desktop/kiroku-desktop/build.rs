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
    let sha = git_cmd(&["rev-parse", "--short=7", "HEAD"]).unwrap_or_else(|| "unknown".into());
    let branch = git_cmd(&["rev-parse", "--abbrev-ref", "HEAD"]).unwrap_or_else(|| "detached".into());
    let dirty = git_cmd(&["status", "--porcelain"]).is_some();
    let is_release = std::env::var("KIROKU_OFFICIAL_RELEASE").is_ok();

    let (title, detail) = if is_release && !dirty {
        ("KIROKU v1.4.2".to_string(), String::new())
    } else {
        let dirty_mark = if dirty { "*" } else { "" };
        (
            "KIROKU-DEV v1.4.2".to_string(),
            format!("{branch} @ {sha}{dirty_mark}"),
        )
    };

    println!("cargo:rustc-env=KIROKU_BUILD_TITLE={title}");
    println!("cargo:rustc-env=KIROKU_BUILD_DETAIL={detail}");
    println!("cargo:rerun-if-env-changed=KIROKU_OFFICIAL_RELEASE");
    tauri_build::build()
}
