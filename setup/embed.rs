//! Puts every explanation for this system into the program, and its icon: those in
//! `explanations/` for Windows and those in `explanations/mac/` for a Mac.

use std::{env, fs, path::Path};

fn main() {
    println!("cargo:rerun-if-changed=explanations");
    println!("cargo:rerun-if-changed=assets/stowaway.ico");
    let root = env::var("CARGO_MANIFEST_DIR").unwrap();
    let windows = env::var("CARGO_CFG_TARGET_OS").unwrap() == "windows";
    let mut files: Vec<_> = fs::read_dir(Path::new(&root).join(if windows { "explanations" } else { "explanations/mac" }))
        .unwrap()
        .map(|f| f.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "toml"))
        .collect();
    files.sort();

    let mut code = String::from("pub const EXPLANATIONS: &[(&str, &str)] = &[\n");
    for file in files {
        let name = file.file_name().unwrap().to_string_lossy().into_owned();
        code += &format!("    ({name:?}, include_str!({:?})),\n", file.to_string_lossy());
    }
    code += "];\n";
    fs::write(Path::new(&env::var("OUT_DIR").unwrap()).join("explanations.rs"), code).unwrap();

    // An app for a Mac has its icon beside it. See `setup/mac/`.
    if !windows {
        return;
    }
    winresource::WindowsResource::new()
        .set_icon("assets/stowaway.ico")
        .set("FileDescription", "Stowaway")
        .set("ProductName", "Stowaway")
        .compile()
        .unwrap();
}
