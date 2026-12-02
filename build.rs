use std::{env, fs, path::PathBuf};

fn main() {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    println!("cargo:rerun-if-changed=packaging/windows.rc");
    println!("cargo:rerun-if-changed=packaging/ae-skin-3d.ico");
    let numeric = format!(
        "{},{},{},0",
        env!("CARGO_PKG_VERSION_MAJOR"),
        env!("CARGO_PKG_VERSION_MINOR"),
        env!("CARGO_PKG_VERSION_PATCH")
    );
    let resource = include_str!("packaging/windows.rc")
        .replace("@VERSION_NUMERIC@", &numeric)
        .replace("@VERSION@", env!("CARGO_PKG_VERSION"));
    let output = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo OUT_DIR")).join("desktop.rc");
    fs::write(&output, resource).expect("Write application version information");
    embed_resource::compile(output, embed_resource::ParamsIncludeDirs(["packaging"]))
        .manifest_required()
        .expect("Compile Windows application resources");
}
