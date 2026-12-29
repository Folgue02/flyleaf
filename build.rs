fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=packaging/icons/flyleaf.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    if let Err(e) = embed_icon() {
        println!("cargo:warning=could not embed the Windows icon: {e}");
    }
}

/// Put the icon and version details in the Windows executable.
#[cfg(windows)]
fn embed_icon() -> std::io::Result<()> {
    let mut res = winresource::WindowsResource::new();
    res.set_icon("packaging/icons/flyleaf.ico");
    res.set("ProductName", "Flyleaf");
    res.set("FileDescription", "Flyleaf");
    res.compile()
}

/// The same when building for Windows on another system, with LLVM's tool.
#[cfg(not(windows))]
fn embed_icon() -> std::io::Result<()> {
    let var = |name: &str| std::env::var(name).map_err(std::io::Error::other);
    let icon = std::path::Path::new(&var("CARGO_MANIFEST_DIR")?).join("packaging/icons/flyleaf.ico");
    let version = var("CARGO_PKG_VERSION")?;
    let (major, minor, patch) =
        (var("CARGO_PKG_VERSION_MAJOR")?, var("CARGO_PKG_VERSION_MINOR")?, var("CARGO_PKG_VERSION_PATCH")?);
    let script = format!(
        r#"1 ICON "{icon}"
1 VERSIONINFO
FILEVERSION {major},{minor},{patch},0
PRODUCTVERSION {major},{minor},{patch},0
FILEOS 0x40004
FILETYPE 0x1
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "000004b0"
        BEGIN
            VALUE "ProductName", "Flyleaf"
            VALUE "FileDescription", "Flyleaf"
            VALUE "FileVersion", "{version}"
            VALUE "ProductVersion", "{version}"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x0, 0x4b0
    END
END
"#,
        icon = icon.display(),
    );
    let out = std::path::PathBuf::from(var("OUT_DIR")?);
    let (source, compiled) = (out.join("flyleaf.rc"), out.join("flyleaf.res"));
    std::fs::write(&source, script)?;
    let status = std::process::Command::new("llvm-rc")
        .arg("/no-preprocess")
        .arg("/fo")
        .arg(&compiled)
        .arg(&source)
        .status()?;
    if !status.success() {
        return Err(std::io::Error::other("llvm-rc failed"));
    }
    println!("cargo:rustc-link-arg-bins={}", compiled.display());
    Ok(())
}
