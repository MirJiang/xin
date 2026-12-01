use std::process::Command;

fn git(args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .args(args)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn build_id() -> String {
    let head = git(&["rev-parse", "--short=8", "HEAD"]).unwrap_or_else(|| "dev".into());
    let dirty = git(&["status", "--porcelain"])
        .map(|s| !s.is_empty())
        .unwrap_or(false);
    if dirty {
        format!("{head}-dirty")
    } else {
        head
    }
}

fn main() {
    // Surface the build in `server_status` / `serverInfo.version`.
    println!("cargo:rustc-env=XIN_BUILD_ID={}", build_id());
    println!("cargo:rerun-if-changed=../.git/HEAD");
    // Update source/pubkey are compiled in with `option_env!`; without these Cargo would
    // reuse a cached build when CI variables change and ship a binary without the key.
    println!("cargo:rerun-if-env-changed=XIN_UPDATE_ENDPOINT");
    println!("cargo:rerun-if-env-changed=XIN_UPDATE_PUBKEY");
    tauri_build::build()
}
