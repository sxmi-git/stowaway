//! Puts every file in `explanations/` into the program, and its icon.

use std::{env, fs, path::Path};

fn main() {
    println!("cargo:rerun-if-changed=explanations");
    println!("cargo:rerun-if-changed=assets/stowaway.ico");
    let root = env::var("CARGO_MANIFEST_DIR").unwrap();
    let mut files: Vec<_> = fs::read_dir(Path::new(&root).join("explanations"))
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

    winresource::WindowsResource::new()
        .set_icon("assets/stowaway.ico")
        .set("FileDescription", "Stowaway")
        .set("ProductName", "Stowaway")
        .compile()
        .unwrap();
}
