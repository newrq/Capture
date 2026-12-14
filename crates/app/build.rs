//! Puts the app icon and version information into `capture.exe` (Explorer, taskbar, Properties).

use std::path::Path;

#[path = "src/icon_art.rs"]
mod icon_art;

fn main() {
    println!("cargo:rerun-if-changed=src/icon_art.rs");
    println!("cargo:rerun-if-changed=assets/icon.png");
    println!("cargo:rerun-if-changed=build.rs");
    let Ok(out) = std::env::var("OUT_DIR") else {
        panic!("cargo did not set OUT_DIR");
    };
    let out = Path::new(&out);
    let write = |name: &str, bytes: &[u8]| {
        if let Err(err) = std::fs::write(out.join(name), bytes) {
            panic!("cannot write {name}: {err}");
        }
    };
    let icon = match icon_art::ico(false) {
        Ok(icon) => icon,
        Err(err) => panic!("cannot build the icon from assets/icon.png: {err}"),
    };
    write("capture.ico", &icon);

    let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_default();
    let numbers: Vec<u16> = version
        .split(['.', '-', '+'])
        .take(3)
        .map(|part| part.parse().unwrap_or(0))
        .collect();
    let [major, minor, patch] = [0, 1, 2].map(|i| numbers.get(i).copied().unwrap_or(0));
    let rc = format!(
        r#"#include <winver.h>
1 ICON "capture.ico"

VS_VERSION_INFO VERSIONINFO
FILEVERSION {major},{minor},{patch},0
PRODUCTVERSION {major},{minor},{patch},0
FILEOS VOS_NT_WINDOWS32
FILETYPE VFT_APP
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "CompanyName", "Capture"
      VALUE "FileDescription", "Capture"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "capture"
      VALUE "LegalCopyright", "GPL-3.0-only"
      VALUE "OriginalFilename", "capture.exe"
      VALUE "ProductName", "Capture"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
    );
    write("capture.rc", rc.as_bytes());
    if let Err(err) =
        embed_resource::compile(out.join("capture.rc"), embed_resource::NONE).manifest_optional()
    {
        panic!("cannot embed the icon: {err}");
    }
}
