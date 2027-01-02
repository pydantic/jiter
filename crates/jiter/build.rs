fn main() {
    #[cfg(feature = "python")]
    pyo3_build_config::use_pyo3_cfgs();
    #[cfg(feature = "simdjson")]
    simdjson();
}

/// Compile simdjson's UTF-8 check on x86-64 and little-endian aarch64. Other targets use the standard library's.
///
/// The build fails without a C++17 compiler or without the submodule.
#[cfg(feature = "simdjson")]
fn simdjson() {
    println!("cargo::rerun-if-changed=src/simd/simdjson.cpp");
    println!("cargo::rerun-if-changed=vendor/simdjson");
    let target = |key| std::env::var(key).unwrap_or_default();
    if !matches!(target("CARGO_CFG_TARGET_ARCH").as_str(), "x86_64" | "aarch64")
        || target("CARGO_CFG_TARGET_ENDIAN") != "little"
    {
        return;
    }
    assert!(
        std::path::Path::new("vendor/simdjson/src").exists(),
        "the `simdjson` feature needs the submodule: run `git submodule update --init`, or use the crate or the sdist"
    );
    cc::Build::new()
        .cpp(true)
        .std("c++17")
        // also in a debug build, where the check would otherwise be hundreds of times slower
        .opt_level(3)
        // the C++ runtime is not linked, and without the flag GCC 10 asks for one of its symbols
        .flag_if_supported("-fno-exceptions")
        .cpp_link_stdlib(None)
        // with `-flto` in CXXFLAGS, as on Arch Linux, GCC would leave no machine code for Rust's linker
        .flag_if_supported("-ffat-lto-objects")
        // Rust's profile flags would bring in clang's profile runtime, which breaks a build with profile-guided
        // optimization
        .inherit_rustflags(false)
        .warnings(false)
        .include("vendor/simdjson/include")
        .include("vendor/simdjson/src")
        .file("src/simd/simdjson.cpp")
        .compile("jiter_simdjson");
    println!("cargo::rustc-cfg=jiter_simdjson");
}
