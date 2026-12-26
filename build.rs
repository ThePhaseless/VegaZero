fn main() {
    println!("cargo:rerun-if-env-changed=VEGAZERO_VERSION_SUFFIX");
    let number = env!("CARGO_PKG_VERSION");
    let version = number.to_string() + &std::env::var("VEGAZERO_VERSION_SUFFIX").unwrap_or_default();
    println!("cargo:rustc-env=VEGAZERO_VERSION={version}");
    if std::env::var_os("CARGO_CFG_WINDOWS").is_none() {
        return;
    }
    for (bin, manifest, description) in [
        ("VegaZero", "src/win/gui.manifest", "VegaZero - NVIDIA texture settings for Lone Echo II"),
        ("vegazero-cli", "src/win/cli.manifest", "VegaZero command line - NVIDIA texture settings for Lone Echo II"),
    ] {
        println!("cargo:rerun-if-changed={manifest}");
        let exe = format!("{bin}.exe");
        winresource::WindowsResource::new()
            .set_language(0x409)
            .set_manifest_file(manifest)
            .set("CompanyName", "VegaZero contributors")
            .set("FileDescription", description)
            .set("FileVersion", &format!("{number}.0"))
            .set("InternalName", &exe)
            .set("LegalCopyright", "MIT License")
            .set("OriginalFilename", &exe)
            .set("ProductName", "VegaZero")
            .set("ProductVersion", &version)
            .compile_for(bin)
            .unwrap();
    }
}
