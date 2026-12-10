use std::{env, fs, path::PathBuf};

fn main() {
    let manifest_dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("manifest dir"));
    let icon_dir = manifest_dir.join("assets/material-icon-theme/png");
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("output dir"));
    let mut icons: Vec<_> = fs::read_dir(&icon_dir)
        .expect("bundled Material Icon Theme PNG directory")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "png"))
        .collect();
    icons.sort();

    let mut generated = String::from("static MATERIAL_ICON_PNGS: &[(&str, &[u8])] = &[\n");
    for path in icons {
        let name = path.file_stem().expect("icon stem").to_string_lossy();
        println!("cargo:rerun-if-changed={}", path.display());
        generated.push_str(&format!(
            "    ({name:?}, include_bytes!({:?})),\n",
            path.to_string_lossy()
        ));
    }
    generated.push_str("];\n");
    fs::write(out_dir.join("material_icon_pngs.rs"), generated).expect("write icon table");

    // Embed LSP server configuration
    let lsp_config = fs::read_to_string(manifest_dir.join("assets/lsp-servers.json"))
        .expect("LSP server config file must exist");
    let lsp_config_bytes = lsp_config.as_bytes();
    let mut lsp_generated = String::from("static LSP_SERVERS_JSON: &[u8] = &[\n");
    for chunk in lsp_config_bytes.chunks(16) {
        let bytes: Vec<String> = chunk.iter().map(|b| format!("0x{:02X}", b)).collect();
        lsp_generated.push_str(&format!("    {},\n", bytes.join(", ")));
    }
    lsp_generated.push_str("];\n");
    lsp_generated.push_str("static LSP_SERVERS_JSON_LEN: usize = ");
    lsp_generated.push_str(&lsp_config_bytes.len().to_string());
    lsp_generated.push_str(";\n");
    fs::write(out_dir.join("lsp_servers_json.rs"), lsp_generated).expect("write lsp config");
    println!("cargo:rerun-if-changed=assets/lsp-servers.json");

    println!("cargo:rerun-if-changed=assets/material-icon-theme/associations.tsv");
    println!("cargo:rerun-if-changed=assets/sublemon-syntaxes.packdump");
}
