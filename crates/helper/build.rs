//! Embeds `sb-helper.manifest` (requireAdministrator) into the Windows exe via the linker,
//! so UAC prompts on launch. Runs on the build host: gate on the target, not on `cfg!(windows)`.

use std::env;
use std::path::PathBuf;

const MANIFEST: &str = "sb-helper.manifest";

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={MANIFEST}");
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(MANIFEST);
    println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
    println!(
        "cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}",
        manifest.display()
    );
    // The execution level comes from the manifest file, not from a generated UAC fragment.
    println!("cargo:rustc-link-arg-bins=/MANIFESTUAC:NO");
    // Static imports resolve from System32 only (0x800 = LOAD_LIBRARY_SEARCH_SYSTEM32): they load
    // before `main`, so a DLL planted next to a copied helper must not be picked up.
    println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
}
