use rand::Rng;
use rand_distr::Alphanumeric;
use std::process::Command;
use vergen_gitcl::{BuildBuilder, Emitter};

/// Sonder: upstream has vergen watch `.git`, so every commit and every fresh
/// checkout built this crate and all that depend on it again, for a commit hash
/// that belongs to Sonder and not to librespot. This asks git once and builds
/// again only when this crate changes.
fn git(arguments: &[&str]) -> String {
    Command::new("git")
        .args(arguments)
        .output()
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
        .unwrap_or_else(|| "unknown".to_owned())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let build = BuildBuilder::default()
        .build_date(true) // outputs 'VERGEN_BUILD_DATE'
        .build()?;

    Emitter::default()
        .add_instructions(&build)?
        .emit()
        .expect("Unable to generate the cargo keys!");
    println!(
        "cargo:rustc-env=VERGEN_GIT_SHA={}",
        git(&["rev-parse", "--short", "HEAD"])
    );
    println!(
        "cargo:rustc-env=VERGEN_GIT_COMMIT_DATE={}",
        git(&["log", "-1", "--format=%cs"])
    );
    let build_id = match std::env::var("SOURCE_DATE_EPOCH") {
        Ok(val) => val,
        Err(_) => rand::rng()
            .sample_iter(Alphanumeric)
            .take(8)
            .map(char::from)
            .collect(),
    };

    println!("cargo:rustc-env=LIBRESPOT_BUILD_ID={build_id}");
    println!("cargo:rerun-if-changed=build.rs");
    Ok(())
}
