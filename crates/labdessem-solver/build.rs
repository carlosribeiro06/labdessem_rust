//! Build script for labdessem-solver.
//!
//! With the `cplex` feature, compiles the C wrapper `csrc/cplex_wrapper.c` against the CPLEX
//! headers of `CPLEX_STUDIO_DIR` and links `libcplex.a` statically. With
//! `LABDESSEM_CPLEX_CHECK_ONLY=1` it does neither, so `cargo check`/`cargo clippy` can type-check
//! the CPLEX backend on a machine without CPLEX; nothing built that way links.
//!
//! The `highs` backend needs nothing from this script.

#![allow(clippy::panic, clippy::expect_used)]

use std::env;
use std::path::{Path, PathBuf};

const STUDIO_DIR_VAR: &str = "CPLEX_STUDIO_DIR";
const CHECK_ONLY_VAR: &str = "LABDESSEM_CPLEX_CHECK_ONLY";
const HEADER: &str = "cplex/include/ilcplex/cplex.h";
const LIBRARY_DIR: &str = "cplex/lib/x86-64_linux/static_pic";
const LIBRARY: &str = "libcplex.a";

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=csrc/cplex_wrapper.c");
    println!("cargo:rerun-if-changed=csrc/cplex_wrapper.h");
    println!("cargo:rerun-if-env-changed={STUDIO_DIR_VAR}");
    println!("cargo:rerun-if-env-changed={CHECK_ONLY_VAR}");

    // With both backends `src/lib.rs` stops the build with `compile_error!`; skipping here keeps
    // that the only message.
    let cplex = env::var_os("CARGO_FEATURE_CPLEX").is_some();
    let highs = env::var_os("CARGO_FEATURE_HIGHS").is_some();
    if !cplex || highs {
        return;
    }

    if env::var(CHECK_ONLY_VAR).is_ok_and(|v| v == "1") {
        println!(
            "cargo:warning={CHECK_ONLY_VAR}=1: the CPLEX wrapper is neither compiled nor linked; \
             this build only type-checks and cannot produce a working binary"
        );
        return;
    }

    let studio = studio_dir();
    let include = studio.join("cplex/include");
    let library_dir = studio.join(LIBRARY_DIR);
    require(&studio.join(HEADER), "the CPLEX C header");
    require(&library_dir.join(LIBRARY), "the static CPLEX library");

    let manifest_dir =
        PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR must be set"));
    let csrc = manifest_dir.join("csrc");

    cc::Build::new()
        .file(csrc.join("cplex_wrapper.c"))
        .include(&csrc)
        .include(&include)
        .std("c99")
        .warnings(true)
        .opt_level(2)
        .compile("labdessem_cplex_wrapper");

    // `cc` already emitted the wrapper; CPLEX follows it on the link line, then the system
    // libraries CPLEX's static archive needs.
    println!("cargo:rustc-link-search=native={}", library_dir.display());
    println!("cargo:rustc-link-lib=static:-bundle=cplex");
    for system in ["m", "pthread", "dl"] {
        println!("cargo:rustc-link-lib=dylib={system}");
    }
}

fn studio_dir() -> PathBuf {
    match env::var_os(STUDIO_DIR_VAR) {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => panic!(
            "\n\nThe `cplex` feature needs {STUDIO_DIR_VAR}: set it to the CPLEX Studio \
             installation directory, the one holding {HEADER} and {LIBRARY_DIR}/{LIBRARY} \
             (e.g. /opt/ibm/ILOG/CPLEX_Studio2211).\n\
             To only type-check without CPLEX, set {CHECK_ONLY_VAR}=1 (cargo check/clippy).\n\n"
        ),
    }
}

fn require(path: &Path, what: &str) {
    assert!(
        path.is_file(),
        "\n\n{STUDIO_DIR_VAR} does not hold {what}: {} is missing.\n\
         A full CPLEX Studio installation is required (the `cplex` executable alone is not \
         enough).\n\n",
        path.display()
    );
}
