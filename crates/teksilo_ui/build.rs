//! Records the commit this binary is built from, for `qleany --version`.
//!
//! A version number alone does not name a build made between two releases: every
//! commit after `2.1.0` and before the next one prints `2.1.0`. The commit does.
//!
//! - In a git checkout of Qleany: `git rev-parse`, with `-dirty` when a tracked
//!   file differs from that commit.
//! - In a crate unpacked from crates.io: the commit `cargo package` recorded in
//!   `.cargo_vcs_info.json`.
//! - Anywhere else (a source archive, no `git` on the PATH): nothing, and
//!   `--version` prints the number alone.
//!
//! It never fails the build.

use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default());
    println!("cargo:rerun-if-changed=build.rs");
    // Only when it is there: cargo takes a watched file that does not exist for
    // one that always changed, and a checkout never has this one.
    if manifest_dir.join(".cargo_vcs_info.json").exists() {
        println!("cargo:rerun-if-changed=.cargo_vcs_info.json");
    }

    let commit = from_git(&manifest_dir)
        .or_else(|| from_cargo_vcs_info(&manifest_dir))
        .unwrap_or_default();
    println!("cargo:rustc-env=QLEANY_BUILD_COMMIT={commit}");
}

fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_string())
}

/// The commit of the checkout this crate is part of, or `None` when it is not
/// in one: the crate may sit, unpacked, inside some other repository.
fn from_git(manifest_dir: &Path) -> Option<String> {
    let toplevel = PathBuf::from(git(manifest_dir, &["rev-parse", "--show-toplevel"])?);
    let here = manifest_dir.canonicalize().ok()?;
    if toplevel
        .join("crates")
        .join("teksilo_ui")
        .canonicalize()
        .ok()?
        != here
    {
        return None;
    }
    let commit = git(manifest_dir, &["rev-parse", "--short=8", "HEAD"])?;
    if commit.is_empty() {
        return None;
    }

    // Run again when the checkout moves to another commit, and when a source
    // file changes, which is what makes the tree differ from its commit.
    for path in ["HEAD", "logs/HEAD", "index"] {
        if let Some(path) = git(manifest_dir, &["rev-parse", "--git-path", path]) {
            let path = PathBuf::from(path);
            let path = if path.is_absolute() {
                path
            } else {
                manifest_dir.join(path)
            };
            println!("cargo:rerun-if-changed={}", path.display());
        }
    }
    println!(
        "cargo:rerun-if-changed={}",
        toplevel.join("crates").display()
    );
    println!(
        "cargo:rerun-if-changed={}",
        toplevel.join("Cargo.toml").display()
    );
    println!(
        "cargo:rerun-if-changed={}",
        toplevel.join("Cargo.lock").display()
    );

    // `--no-optional-locks`: a plain `git status` refreshes the index, which is
    // one of the files watched above, and the crate would be built again every
    // time.
    let dirty = git(
        manifest_dir,
        &[
            "--no-optional-locks",
            "status",
            "--porcelain",
            "--untracked-files=no",
        ],
    )
    .is_some_and(|changes| !changes.is_empty());
    Some(if dirty {
        format!("{commit}-dirty")
    } else {
        commit
    })
}

/// The commit `cargo package` wrote into the crate it built: `"sha1": "<hex>"`,
/// and `"dirty": true` when it was made with `--allow-dirty` from a changed tree.
fn from_cargo_vcs_info(manifest_dir: &Path) -> Option<String> {
    let info = std::fs::read_to_string(manifest_dir.join(".cargo_vcs_info.json")).ok()?;
    let after = info.split("\"sha1\"").nth(1)?;
    let hex: String = after
        .chars()
        .skip_while(|c| !c.is_ascii_hexdigit())
        .take_while(char::is_ascii_hexdigit)
        .take(8)
        .collect();
    if hex.len() != 8 {
        return None;
    }
    let dirty = info
        .split("\"dirty\"")
        .nth(1)
        .is_some_and(|after| after.trim_start_matches([':', ' ']).starts_with("true"));
    Some(if dirty { format!("{hex}-dirty") } else { hex })
}
