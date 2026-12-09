use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    link_clang_runtime();
    build_holder();
    tauri_build::build()
}

/// The holder (`hold/`, `pitwall-hold`), the process that keeps a terminal's or a chat's child
/// alive past Pitwall's own end, is a binary of its own beside the app (`bundle.externalBin`):
/// built here for the app's target, optimized and with `panic = "unwind"` (a panic in its
/// terminal model is caught and the child kept; the app's release aborts), in a target folder of
/// its own so that the two builds never wait for each other's lock.
fn build_holder() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets it"));
    let target = std::env::var("TARGET").expect("cargo sets it");
    let hold = manifest.join("hold");
    println!("cargo:rerun-if-changed=hold/src");
    println!("cargo:rerun-if-changed=hold/Cargo.toml");
    println!("cargo:rerun-if-changed=hold/Cargo.lock");
    let exe = if target.contains("windows") { ".exe" } else { "" };
    let dest = manifest.join("binaries").join(format!("pitwall-hold-{target}{exe}"));
    let target_dir = manifest.join("target").join("hold");
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let status = Command::new(cargo)
        .args(["build", "--release", "--locked", "--bin", "pitwall-hold", "--target", &target, "--manifest-path"])
        .arg(hold.join("Cargo.toml"))
        .env("CARGO_TARGET_DIR", &target_dir)
        .env("CARGO_PROFILE_RELEASE_PANIC", "unwind")
        .env("CARGO_PROFILE_RELEASE_LTO", "true")
        .env("CARGO_PROFILE_RELEASE_CODEGEN_UNITS", "1")
        .env("CARGO_PROFILE_RELEASE_OPT_LEVEL", "3")
        .env("CARGO_PROFILE_RELEASE_STRIP", "true")
        .env("CARGO_PROFILE_RELEASE_DEBUG", "false")
        .env("CARGO_PROFILE_RELEASE_INCREMENTAL", "false")
        // The app's own flags are for its own build, and none from Cargo's configuration either
        // (set, even empty, this one is the only flags Cargo reads): a `-C panic=abort` there
        // would turn a caught panic of the model into a session lost. `main.rs` refuses to build
        // without unwinding all the same.
        .env("CARGO_ENCODED_RUSTFLAGS", "")
        .env_remove("RUSTFLAGS")
        .env_remove("CARGO_BUILD_RUSTFLAGS")
        .env_remove("CARGO_BUILD_TARGET_DIR")
        .status()
        .expect("cargo runs");
    assert!(status.success(), "the holder (src-tauri/hold) didn't build");
    let built = target_dir.join(&target).join("release").join(format!("pitwall-hold{exe}"));
    copy_if_changed(&built, &dest);
    // The core's tests run tabs in holders of their own from it (`core/hold.rs`).
    println!("cargo:rustc-env=PITWALL_HOLD_SIDECAR={}", dest.display());
}

/// Copies only a binary that changed, so that `tauri dev`'s watcher doesn't take the copy for an edit.
fn copy_if_changed(from: &Path, to: &Path) {
    let new = std::fs::read(from).expect("the holder was built");
    if std::fs::read(to).ok().as_deref() == Some(new.as_slice()) {
        return;
    }
    std::fs::create_dir_all(to.parent().expect("a folder")).expect("binaries/ is made");
    let temp = to.with_extension("tmp");
    std::fs::write(&temp, &new).expect("the holder is copied");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&temp, std::fs::Permissions::from_mode(0o755)).expect("the holder runs");
    }
    std::fs::rename(&temp, to).expect("the holder is copied");
}

/// macOS: whisper.cpp's Metal code asks for the system's version as it runs (`@available`), and
/// clang makes that a call to `__isPlatformVersionAtLeast` wherever the deployment target is
/// below the version asked for: in a release, whose target `tauri build` sets from
/// `bundle.macOS.minimumSystemVersion`. The function is in clang's runtime library, which
/// rustc's link (`-nodefaultlibs`) leaves out, so the release's link failed; it is linked here,
/// from the toolchain that compiled whisper.cpp. A build without a target (CI, `tauri dev`) has
/// no such call and takes nothing from it.
fn link_clang_runtime() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    let dir = Command::new("xcrun")
        .args(["clang", "--print-runtime-dir"])
        .output()
        .ok()
        .filter(|out| out.status.success())
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .map(|dir| dir.trim().to_string())
        .filter(|dir| {
            std::path::Path::new(dir)
                .join("libclang_rt.osx.a")
                .is_file()
        });
    match dir {
        Some(dir) => {
            println!("cargo:rustc-link-search=native={dir}");
            println!("cargo:rustc-link-lib=static=clang_rt.osx");
        }
        None => println!("cargo:warning=clang's runtime library (libclang_rt.osx.a) wasn't found: a release build may not link"),
    }
}
