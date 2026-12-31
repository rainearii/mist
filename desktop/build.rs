use std::{env, fs, path::Path};

/// Puts the games listed in ../games into the program, for launcher/listings.rs.
fn listings() {
    println!("cargo:rerun-if-changed=../games");
    let games = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap()).join("../games");
    let mut folders: Vec<_> = fs::read_dir(games)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    folders.retain(|path| path.is_dir());
    folders.sort();
    let mut code = String::from("&[\n");
    for folder in folders {
        let id = folder.file_name().unwrap().to_str().unwrap();
        let badge = folder.join("badge.png");
        let badge = if badge.is_file() {
            format!("Some(include_bytes!({:?}))", badge.to_str().unwrap())
        } else {
            "None".into()
        };
        let game = folder.join("game.json");
        code += &format!("({id:?}, include_str!({:?}), {badge}),\n", game.to_str().unwrap());
    }
    fs::write(Path::new(&env::var("OUT_DIR").unwrap()).join("listings.rs"), code + "]").unwrap();
}

fn main() {
    println!("cargo:rerun-if-changed=icons/icon.ico");
    println!("cargo:rerun-if-changed=icons/icon.png");
    listings();
    tauri_build::build()
}
