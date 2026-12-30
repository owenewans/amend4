//! Amane links against libpam. The few functions it calls are in `src/services/password.rs`, so an
//! empty library takes the place of the real one, and nobody has to have that installed.

use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo::rerun-if-changed=build.rs");

    tell_version();

    let folder = PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo says where to build"));

    std::fs::write(folder.join("libpam.a"), "!<arch>\n").expect("the build folder can be written to");

    println!("cargo::rustc-link-search=native={}", folder.display());
}

fn git(folder: &str, words: &[&str]) -> Option<String> {
    let output = Command::new("git").arg("-C").arg(folder).args(words).output().ok()?;

    output.status.success().then(|| String::from_utf8_lossy(&output.stdout).trim().to_string())
}

fn tell_version() {
    let folder = std::env::var("CARGO_MANIFEST_DIR").expect("cargo says where the source is");

    let is_ours = git(&folder, &["rev-parse", "--show-toplevel"])
        .is_some_and(|root| Path::new(&root).canonicalize().ok() == Path::new(&folder).canonicalize().ok());

    let ask = |words: &[&str]| if is_ours { git(&folder, words).unwrap_or_default() } else { String::new() };

    let commit = ask(&["rev-parse", "HEAD"]);
    let changed = if ask(&["status", "--porcelain"]).is_empty() { "" } else { "1" };

    let branch = std::env::var("AMEND4_BRANCH").ok().filter(|name| !name.is_empty());
    let branch = branch.unwrap_or_else(|| ask(&["branch", "--show-current"]));

    let version = std::env::var("AMEND4_VERSION").ok().filter(|number| !number.is_empty());
    let version = version.unwrap_or_else(|| std::env::var("CARGO_PKG_VERSION").expect("cargo says the version"));

    println!("cargo::rustc-env=AMEND4_VERSION={version}");
    println!("cargo::rustc-env=AMEND4_COMMIT={commit}");
    println!("cargo::rustc-env=AMEND4_BRANCH={branch}");
    println!("cargo::rustc-env=AMEND4_CHANGED={changed}");
    println!("cargo::rerun-if-env-changed=AMEND4_BRANCH");
    println!("cargo::rerun-if-env-changed=AMEND4_VERSION");

    let own = ["src", "assets", "plugins", "vendor", "Cargo.toml", "Cargo.lock"].map(|name| Path::new(&folder).join(name));

    let known = ["HEAD", "logs/HEAD"].map(|name| Path::new(&folder).join(ask(&["rev-parse", "--git-path", name])));

    for path in own.iter().chain(known.iter().filter(|_| is_ours)).filter(|path| path.exists()) {
        println!("cargo::rerun-if-changed={}", path.display());
    }
}
