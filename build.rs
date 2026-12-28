//! Amane links against libpam. The few functions it calls are in `src/services/password.rs`, so an
//! empty library takes the place of the real one, and nobody has to have that installed.

use std::path::PathBuf;

fn main() {
    println!("cargo::rerun-if-changed=build.rs");

    let folder = PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo says where to build"));

    std::fs::write(folder.join("libpam.a"), "!<arch>\n").expect("the build folder can be written to");

    println!("cargo::rustc-link-search=native={}", folder.display());
}
