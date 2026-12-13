//! Embeds the app icon and the version details into the Windows executable,
//! so Explorer, the Start menu and the taskbar show the brand's icon, and
//! lists the text catalogs (`src/i18n/locales/*.json`) for `src/i18n.rs`.

/// Writes `$OUT_DIR/locales.rs`: one `(code, include_str!(file))` per
/// catalog file, sorted by code, so a new language needs only its file.
fn embed_locales() {
    let manifest = std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR");
    let dir = std::path::Path::new(&manifest).join("src").join("i18n").join("locales");
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut files: Vec<(String, std::path::PathBuf)> = std::fs::read_dir(&dir)
        .expect("the text catalogs folder src/i18n/locales")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .filter_map(|p| Some((p.file_stem()?.to_str()?.to_owned(), p)))
        .collect();
    files.sort();
    let mut out = String::from("&[\n");
    for (code, path) in &files {
        println!("cargo:rerun-if-changed={}", path.display());
        out.push_str(&format!("    ({code:?}, include_str!({:?})),\n", path.display().to_string()));
    }
    out.push(']');
    let target = std::path::Path::new(&std::env::var("OUT_DIR").expect("OUT_DIR")).join("locales.rs");
    std::fs::write(target, out).expect("write locales.rs");
}

fn main() {
    embed_locales();
    println!("cargo:rerun-if-changed=assets/brand/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut res = winresource::WindowsResource::new();
    res.set_icon("assets/brand/icon.ico");
    res.set("ProductName", "Ultimate PC Manager");
    res.set("FileDescription", "Ultimate PC Manager");
    res.set("OriginalFilename", "Ultimate PC Manager.exe");
    res.compile().expect("could not embed the Windows icon (is the Windows SDK installed?)");
}
