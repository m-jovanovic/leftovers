//! Gives the Windows program its icon and version details. The manifest comes
//! from GPUI.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=icons/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    winresource::WindowsResource::new()
        // GPUI looks for the window's icon under this name.
        .set_icon_with_id("icons/icon.ico", "1")
        .set("ProductName", "Leftovers")
        // Task Manager shows this one.
        .set("FileDescription", "Leftovers")
        .set("LegalCopyright", "MIT licence")
        .compile()
        .expect("the Windows resources could not be compiled");
}
