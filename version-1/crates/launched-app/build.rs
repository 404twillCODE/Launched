fn main() {
    #[cfg(windows)]
    {
        let ico =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/launched.ico");
        println!("cargo:rerun-if-changed={}", ico.display());
        if ico.exists() {
            let mut res = winresource::WindowsResource::new();
            res.set_icon(ico.to_str().unwrap());
            res.set("ProductName", "Launched");
            res.set("FileDescription", "Launched");
            res.set("LegalCopyright", "MIT License");
            if let Err(e) = res.compile() {
                println!("cargo:warning=could not embed icon/version resource: {e}");
            }
        }
    }
}
