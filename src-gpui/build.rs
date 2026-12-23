use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let manifest_dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let icon_path = manifest_dir
        .join("../resources/icons/icon.ico")
        .canonicalize()
        .expect("resources/icons/icon.ico must exist");

    println!("cargo:rerun-if-changed={}", icon_path.display());

    // Strip Windows extended-length prefix (\\?\) so windres parses the path cleanly
    let raw_icon = icon_path.to_string_lossy();
    let clean_icon = raw_icon.strip_prefix(r"\\?\").unwrap_or(&raw_icon);
    let escaped_icon = clean_icon.replace('\\', "\\\\");

    let out_dir = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let rc_path = out_dir.join("keystone.rc");
    let res_obj = out_dir.join("keystone_res.o");

    let rc_content = format!(
        r#"#pragma code_page(65001)
1 ICON "{escaped_icon}"
1 VERSIONINFO
FILEVERSION 0,2,0,0
PRODUCTVERSION 0,2,0,0
FILEOS 0x00040004
FILETYPE 0x00000001
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "ProductName", "Keystone\0"
      VALUE "FileDescription", "Keystone — Database & SSH Vault + MCP\0"
      VALUE "FileVersion", "0.2.0\0"
      VALUE "ProductVersion", "0.2.0\0"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x0409, 1200
  END
END
"#
    );

    fs::write(&rc_path, rc_content).expect("write keystone.rc");

    let status = Command::new("windres")
        .args([
            "-i",
            rc_path.to_str().unwrap(),
            "-o",
            res_obj.to_str().unwrap(),
            "-O",
            "coff",
        ])
        .status()
        .expect("failed to invoke windres (ensure C:\\msys64\\ucrt64\\bin is in PATH)");

    assert!(status.success(), "windres failed compiling keystone.rc");
    println!("cargo:rustc-link-arg-bin=keystone={}", res_obj.display());
}
