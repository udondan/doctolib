//! Sets `cfg(sign_in_window)` if `doctolib` can open a sign-in window: always on
//! macOS and Windows, and on Linux with the `window` feature, which requires
//! WebKitGTK.

fn main() {
    println!("cargo::rustc-check-cfg=cfg(sign_in_window)");
    println!("cargo::rerun-if-changed=build.rs");
    let feature = std::env::var_os("CARGO_FEATURE_WINDOW").is_some();
    let system = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let always = matches!(&*system, "macos" | "windows");
    if always || (system == "linux" && feature) {
        println!("cargo::rustc-cfg=sign_in_window");
    }
}
