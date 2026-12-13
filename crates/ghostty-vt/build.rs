//! Links the static libghostty-vt that `scripts/bootstrap-deps.sh` builds.
//!
//! Set `GHOSTTY_VT_PREFIX` to use another install prefix. With the `bindgen`
//! feature the build also regenerates `src/bindings.rs` from the headers.

use std::env;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-env-changed=GHOSTTY_VT_PREFIX");
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let prefix = env::var_os("GHOSTTY_VT_PREFIX")
        .map(PathBuf::from)
        .unwrap_or_else(|| manifest_dir.join("../../vendor/prefix"));
    let library = prefix.join("lib/libghostty-vt.a");
    if !library.exists() {
        panic!(
            "{} not found. Run scripts/bootstrap-deps.sh, or set GHOSTTY_VT_PREFIX to a libghostty-vt install prefix.",
            library.display()
        );
    }
    println!("cargo:rerun-if-changed={}", library.display());
    println!("cargo:rustc-link-search=native={}", prefix.join("lib").display());
    println!("cargo:rustc-link-lib=static=ghostty-vt");

    #[cfg(feature = "bindgen")]
    generate(&prefix, &manifest_dir);
}

#[cfg(feature = "bindgen")]
fn generate(prefix: &std::path::Path, manifest_dir: &std::path::Path) {
    let include = prefix.join("include");
    let bindings = bindgen::Builder::default()
        .header(include.join("ghostty/vt.h").to_str().unwrap())
        .clang_arg(format!("-I{}", include.display()))
        .clang_arg("-DGHOSTTY_STATIC")
        .allowlist_function("ghostty_.*")
        .allowlist_type("Ghostty.*")
        .allowlist_var("GHOSTTY_.*")
        // C enums become integer constants, so a value from a newer library
        // is never undefined behavior.
        .default_enum_style(bindgen::EnumVariation::Consts)
        .prepend_enum_name(false)
        .layout_tests(false)
        .generate_comments(false)
        .derive_default(true)
        .generate()
        .expect("generating libghostty-vt bindings");
    bindings
        .write_to_file(manifest_dir.join("src/bindings.rs"))
        .expect("writing src/bindings.rs");
}
