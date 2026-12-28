//! Puts the icon and version details into the .exe.
use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    fs::copy("assets/icon.ico", out.join("icon.ico")).unwrap();
    let v = env::var("CARGO_PKG_VERSION").unwrap();
    let n = v.replace('.', ",");
    fs::write(out.join("app.rc"), format!(r#"1 ICON "icon.ico"
1 VERSIONINFO
FILEVERSION {n},0
PRODUCTVERSION {n},0
BEGIN
  BLOCK "StringFileInfo" BEGIN BLOCK "040904b0" BEGIN
    VALUE "FileDescription", "CCTV Manager"
    VALUE "ProductName", "CCTV Manager"
    VALUE "ProductVersion", "{v}"
    VALUE "FileVersion", "{v}"
  END END
  BLOCK "VarFileInfo" BEGIN VALUE "Translation", 0x409, 1200 END
END
"#)).unwrap();
    // Run inside the output folder with plain file names: windres cannot handle "&" in a path.
    let ok = Command::new("windres").current_dir(&out).args(["app.rc", "-O", "coff", "-o", "app.o"]).status().expect("windres (part of the MinGW compiler)").success();
    assert!(ok, "the icon could not be added");
    println!("cargo:rustc-link-arg-bins={}", out.join("app.o").display());
}
