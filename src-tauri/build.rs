use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    link_clang_runtime();
    build_holder();
    build_command();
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
        // On Windows it brings the C runtime inside it: it runs from a folder of its own, on
        // machines that may have no `VCRUNTIME140.dll`.
        .env("CARGO_ENCODED_RUSTFLAGS", if target.contains("windows") { "-Ctarget-feature=+crt-static" } else { "" })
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

/// The `pitwall` command on Windows (`command/`), where the app has no console to answer in: a
/// console program of its own, packed beside the app as `cli\pitwall.exe`
/// (`tauri.windows.conf.json`). Built here as the holder is, only for Windows. It brings the C
/// runtime inside it: nothing else in its folder does.
fn build_command() {
    let target = std::env::var("TARGET").expect("cargo sets it");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets it"));
    for file in ["command/src", "command/Cargo.toml", "command/Cargo.lock", "src/caller.rs", "src/cli.rs", "src/i18n.rs", "src/line.rs", "../src/locales", "Cargo.toml"] {
        println!("cargo:rerun-if-changed={file}");
    }
    let target_dir = manifest.join("target").join("command");
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let status = Command::new(cargo)
        .args(["build", "--release", "--locked", "--bin", "pitwall", "--target", &target, "--manifest-path"])
        .arg(manifest.join("command").join("Cargo.toml"))
        .env("PITWALL_VERSION", std::env::var("CARGO_PKG_VERSION").expect("cargo sets it"))
        .env("CARGO_TARGET_DIR", &target_dir)
        .env("CARGO_PROFILE_RELEASE_LTO", "true")
        .env("CARGO_PROFILE_RELEASE_CODEGEN_UNITS", "1")
        .env("CARGO_PROFILE_RELEASE_STRIP", "true")
        .env("CARGO_PROFILE_RELEASE_INCREMENTAL", "false")
        // The only flags it is built with (see the holder's).
        .env("CARGO_ENCODED_RUSTFLAGS", "-Ctarget-feature=+crt-static")
        .env_remove("RUSTFLAGS")
        .env_remove("CARGO_BUILD_RUSTFLAGS")
        .env_remove("CARGO_BUILD_TARGET_DIR")
        .status()
        .expect("cargo runs");
    assert!(status.success(), "the pitwall command (src-tauri/command) didn't build");
    copy_if_changed(&target_dir.join(&target).join("release").join("pitwall.exe"), &manifest.join("binaries").join("pitwall-command.exe"));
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
