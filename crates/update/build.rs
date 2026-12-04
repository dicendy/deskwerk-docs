//! Embeds the update configuration named by `DESKWERK_UPDATE_CONFIG` (a JSON file, see
//! README.md). Without it the build has no update checks.

use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-env-changed=DESKWERK_UPDATE_CONFIG");
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    let text = match env::var_os("DESKWERK_UPDATE_CONFIG").filter(|p| !p.is_empty()) {
        Some(path) => {
            let path = PathBuf::from(path);
            println!("cargo:rerun-if-changed={}", path.display());
            let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("DESKWERK_UPDATE_CONFIG {}: {e}", path.display()));
            if let Err(e) = serde_json::from_str::<serde_json::Value>(&text) {
                panic!("DESKWERK_UPDATE_CONFIG {} is not JSON: {e}", path.display());
            }
            format!("Some({text:?})")
        }
        None => "None".to_owned(),
    };
    fs::write(out.join("embedded_config.rs"), format!("pub(crate) const EMBEDDED: Option<&str> = {text};\n")).expect("write embedded_config.rs");
}
