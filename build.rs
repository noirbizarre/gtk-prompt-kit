//! Locates the native Polkit libraries.
//!
//! `pkg-config` also emits the link flags, so the FFI module needs no
//! `#[link]` attributes that could drift from what is installed.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    // `libpolkit-agent-1` depends on `libpolkit-gobject-1`; both ship in the
    // same package and in the same pkg-config file.
    if let Err(error) = pkg_config::Config::new()
        .atleast_version("0.105")
        .probe("polkit-agent-1")
    {
        // A plain panic prints the message verbatim in Cargo's output, which
        // is the one place a person building from source looks.
        panic!(
            "\n\nThe Polkit development files were not found: {error}\n\n\
             gtk-prompt-kit links against libpolkit-agent-1 through pkg-config.\n\
             Install them, then build again:\n\
             \x20 Arch Linux:    sudo pacman -S polkit\n\
             \x20 Debian/Ubuntu: sudo apt install libpolkit-agent-1-dev\n\
             \x20 Fedora:        sudo dnf install polkit-devel\n\n"
        );
    }
}
