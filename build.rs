fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=ui/");
    println!("cargo:rerun-if-changed=ui/newtab/");

    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        res.set("ProductName", "Light Browser");
        res.set("FileDescription", "Light Browser");
        res.set("OriginalFilename", "light-browser.exe");
        res.set("InternalName", "light-browser");
        res.set("FileVersion", "1.0.0.0");
        res.set("ProductVersion", "1.0.0");
        if let Err(e) = res.compile() {
            panic!("Failed to compile Windows icon/version resource: {e}");
        }
    }
}
