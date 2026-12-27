//! Names the source commit of this build, and links the page side of the browser version.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../web/library.js");
    println!("cargo:rerun-if-env-changed=SOURCE_COMMIT");
    let commit = std::env::var("SOURCE_COMMIT").unwrap_or_default();
    let commit = if commit.is_empty() { "unknown" } else { &commit };
    // tools/portable.py finds these words in the finished program.
    println!("cargo:rustc-env=MIST_SOURCE=Mist source commit {commit}");
    // Nested scripts overflow the 1 MB that MSVC gives a debug build. Linux has 8 MB.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bins=/STACK:8388608");
    }
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("emscripten") {
        return;
    }
    let root = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    println!("cargo:rustc-link-arg-bins=--js-library={root}/../../web/library.js");
    println!("cargo:rustc-link-arg-bins=-lidbfs.js");
    for setting in [
        "ENVIRONMENT=worker,node",
        "EXIT_RUNTIME=0",
        "ALLOW_MEMORY_GROWTH=1",
        "STACK_SIZE=4MB",
    ] {
        println!("cargo:rustc-link-arg-bins=-s{setting}");
    }
}
