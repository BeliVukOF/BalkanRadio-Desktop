use std::{env, fs, process::Command};

const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security><requestedPrivileges><requestedExecutionLevel level="asInvoker" uiAccess="false"/></requestedPrivileges></security>
  </trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application><supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/></application>
  </compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
      <activeCodePage xmlns="http://schemas.microsoft.com/SMI/2019/WindowsSettings">UTF-8</activeCodePage>
    </windowsSettings>
  </application>
</assembly>"#;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/icon.ico");
    let out = env::var("OUT_DIR").unwrap();
    let version = env::var("CARGO_PKG_VERSION").unwrap();
    let numbers = version.replace('.', ",");
    let rc = format!(
        r#"1 ICON "icon.ico"
1 24 "app.manifest"
1 VERSIONINFO
FILEVERSION {numbers},0
PRODUCTVERSION {numbers},0
FILEOS 0x40004
FILETYPE 1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "ProductName", "Balkan Radio"
      VALUE "ProductVersion", "{version}"
      VALUE "FileDescription", "Balkan Radio"
      VALUE "FileVersion", "{version}"
      VALUE "CompanyName", "BeliVukOF"
      VALUE "LegalCopyright", "Copyright (c) 2026 BeliVukOF, MIT License"
      VALUE "OriginalFilename", "balkan-radio.exe"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 0x4b0
  END
END
"#
    );
    fs::copy("assets/icon.ico", format!("{out}/icon.ico")).unwrap();
    fs::write(format!("{out}/app.manifest"), MANIFEST).unwrap();
    fs::write(format!("{out}/app.rc"), rc).unwrap();
    // Relative names, because windres breaks on spaces in paths.
    let status = Command::new("windres")
        .args(["app.rc", "app-res.o"])
        .current_dir(&out)
        .status()
        .expect("windres (part of MinGW GCC) must be on PATH");
    assert!(status.success(), "windres failed");
    println!("cargo:rustc-link-arg-bins={out}/app-res.o");

    // MinGW links its own default-manifest.o next to ours, and two manifests leave Windows to pick
    // one. gcc finds assets/default-manifest.o first and skips it, because that path is relative.
    println!("cargo:rustc-link-arg-bins=-Bassets");
}
