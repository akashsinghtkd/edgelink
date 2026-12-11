//! Windows: embed the app icon and version details into edgelink.exe (needs windres from MinGW).

fn main() {
    println!("cargo:rerun-if-changed=packaging/windows/edgelink.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let ico = std::fs::canonicalize("packaging/windows/edgelink.ico").unwrap();
    let ver = std::env::var("CARGO_PKG_VERSION").unwrap();
    let nums: Vec<u32> = ver.split('.').map(|n| n.parse().unwrap_or(0)).collect();
    let (a, b, c) = (nums[0], nums.get(1).copied().unwrap_or(0), nums.get(2).copied().unwrap_or(0));
    let rc = format!(
        r#"1 ICON "{ico}"
1 VERSIONINFO
FILEVERSION {a},{b},{c},0
PRODUCTVERSION {a},{b},{c},0
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "CompanyName", "EdgeLink"
      VALUE "FileDescription", "EdgeLink"
      VALUE "FileVersion", "{ver}"
      VALUE "InternalName", "edgelink"
      VALUE "OriginalFilename", "edgelink.exe"
      VALUE "ProductName", "EdgeLink"
      VALUE "ProductVersion", "{ver}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#,
        ico = ico.display().to_string().replace('\\', "/"),
    );
    let rc_path = out.join("edgelink.rc");
    let obj = out.join("edgelink-res.o");
    std::fs::write(&rc_path, rc).unwrap();
    let host_windows = cfg!(windows);
    let windres = std::env::var("WINDRES").unwrap_or_else(|_| {
        if host_windows { "windres".into() } else { "x86_64-w64-mingw32-windres".into() }
    });
    let ok = std::process::Command::new(&windres)
        .args(["-O", "coff", "-i"])
        .arg(&rc_path)
        .arg("-o")
        .arg(&obj)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if ok {
        println!("cargo:rustc-link-arg-bins={}", obj.display());
    } else {
        println!("cargo:warning=windres not found: edgelink.exe will have no icon");
    }
}
