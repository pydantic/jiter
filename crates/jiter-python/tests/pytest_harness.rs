//! Builds the extension from this tree and runs pytest against it, so that `cargo mutants` can
//! judge mutants of the Python code by the Python tests: see `scripts/mutants.py --python`.
//!
//! Ignored by default, `cargo test` should not build a wheel.
use std::path::Path;
use std::process::Command;

/// Run `uv` in an environment of this tree's own, under `target`. `cargo mutants` works in a copy
/// of the tree, and an environment copied along with it keeps the extension it was copied with.
fn uv(root: &Path, args: &[&str]) {
    let output = Command::new("uv")
        .args(args)
        .current_dir(root)
        .env("UV_PROJECT_ENVIRONMENT", root.join("target/pytest-harness-venv"))
        .env_remove("VIRTUAL_ENV")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "uv {args:?} failed\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
#[ignore = "builds the extension and runs pytest, for mutation testing"]
fn pytest() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    uv(
        &root,
        &[
            "run",
            "maturin",
            "develop",
            "--uv",
            "-m",
            "crates/jiter-python/Cargo.toml",
        ],
    );
    uv(
        &root,
        &[
            "run",
            "--no-sync",
            "pytest",
            "crates/jiter-python/tests",
            "-x",
            "-q",
            "-p",
            "no:cacheprovider",
        ],
    );
}
