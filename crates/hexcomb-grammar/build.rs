//! Puts the licences of everything in a grammar's program into it, because it is published as a single file.
use std::{env, fs, path::Path};

fn main() {
    println!("cargo:rerun-if-env-changed=HEXCOMB_NOTICES");
    let text = env::var("HEXCOMB_NOTICES").ok().map(|f| {
        println!("cargo:rerun-if-changed={f}");
        fs::read_to_string(f).expect("the file with the licences")
    });
    let to = Path::new(&env::var_os("OUT_DIR").unwrap()).join("notices.txt");
    fs::write(to, text.unwrap_or_default()).unwrap()
}
