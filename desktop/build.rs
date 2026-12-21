#[path = "src/ui_set.rs"]
mod ui_set;
use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=src/ui_set.rs");
    println!("cargo:rerun-if-changed=ui");
    let entry = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("ui/App.tsx");
    let bundle = nsh_bundler::bundle(&nsh_bundler::BundleOptions {
        entry,
        minify: env::var("PROFILE").as_deref() == Ok("release"),
        ui_sets: vec![nsh_base::registry_of([ui_set::CONNECTION_CONTROLS]).into()],
        validate_output: true,
        ..Default::default()
    })
    .unwrap_or_else(|e| panic!("NSH TSX: {e}"));
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("app.js"),
        bundle.code,
    )
    .unwrap();
}
