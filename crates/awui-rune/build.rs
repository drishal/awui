//! Bake the build shell's runtime libraries into RUNPATH.
//!
//! The window dlopens library names at run time: winit loads `libwayland-client`,
//! wgpu loads `libvulkan`, and X11 fallback loads `libX11`. In devenv those come
//! from `LD_LIBRARY_PATH`, which an ordinary shell on NixOS does not set, so a
//! binary built in the shell fails with "The wayland library could not be loaded".
//! The executable's own RUNPATH is searched for a `dlopen` it makes, so recording
//! the same directories at link time makes the client start from anywhere.
//!
//! The paths are the build environment's store paths, the same ones a Nix wrapper
//! would export; they are only emitted on Linux and only when the variable is set.
//!
//! A released client (scripts/package-rune.mjs) runs on other computers, so it records none. It says so with
//! `AWUI_RUNE_PORTABLE`: clearing LD_LIBRARY_PATH is not enough, because cargo sets it again for a build script.
use std::path::Path;

/// The icon Explorer, the taskbar and the installer show, and the name Task Manager does.
#[cfg(windows)]
fn windows_resources() {
    println!("cargo:rerun-if-changed=assets/awui.ico");
    let mut resources = winresource::WindowsResource::new();
    resources.set_icon_with_id("assets/awui.ico", "1").set("FileDescription", "awui").set("ProductName", "awui");
    resources.compile().expect("the icon and version resource");
}

#[cfg(not(windows))]
fn windows_resources() {}

fn main() {
    windows_resources();
    println!("cargo:rerun-if-env-changed=LD_LIBRARY_PATH");
    println!("cargo:rerun-if-env-changed=AWUI_RUNE_PORTABLE");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("linux") || std::env::var_os("AWUI_RUNE_PORTABLE").is_some() {
        return;
    }
    let Some(paths) = std::env::var_os("LD_LIBRARY_PATH") else { return };
    for dir in std::env::split_paths(&paths) {
        if dir.is_absolute() && Path::new(&dir).is_dir() {
            println!("cargo:rustc-link-arg=-Wl,-rpath,{}", dir.display());
        }
    }
}
