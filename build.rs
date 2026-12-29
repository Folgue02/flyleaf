fn main() {
    println!("cargo:rerun-if-changed=packaging/icons/flyleaf.ico");
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("packaging/icons/flyleaf.ico");
        res.set("ProductName", "Flyleaf");
        res.set("FileDescription", "Flyleaf");
        if let Err(e) = res.compile() {
            println!("cargo:warning=could not embed the Windows icon: {e}");
        }
    }
}
