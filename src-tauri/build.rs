fn main() {
    // Without staged sidecars, a plain Cargo build must not copy empty files
    // over sibling workspace binaries (especially dl-server during tests).
    let triple = std::env::var("TARGET").unwrap();
    let suffix = if triple.contains("windows") {
        ".exe"
    } else {
        ""
    };
    let mut staged = true;
    for name in ["dl-cli", "dl-server", "yt-dlp", "deno"] {
        let path = format!("binaries/{name}-{triple}{suffix}");
        println!("cargo:rerun-if-changed={path}");
        staged &= std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() > 0);
    }
    if !staged && std::env::var_os("TAURI_CONFIG").is_none() {
        std::env::set_var("TAURI_CONFIG", r#"{"bundle":{"externalBin":[]}}"#);
    }
    tauri_build::build()
}
