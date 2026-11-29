//! Embeds the app icon and version details in `grif.exe` (Windows).
//!
//! The icon is the committed `assets/grif.ico`, generated from `src/icon.rs`. Without it the
//! executable still builds, with a warning and no icon; `GRIF_WRITE_ICO=1 cargo test icon`
//! writes it again.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let dir =
        std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let icon = dir.join("assets").join("grif.ico");
    println!("cargo:rerun-if-changed={}", icon.display());

    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    let version = std::env::var("CARGO_PKG_VERSION").expect("CARGO_PKG_VERSION");
    let field = |name: &str| std::env::var(name).unwrap_or_else(|_| "0".into());
    let (major, minor, patch) = (
        field("CARGO_PKG_VERSION_MAJOR"),
        field("CARGO_PKG_VERSION_MINOR"),
        field("CARGO_PKG_VERSION_PATCH"),
    );

    let icon_line = if icon.is_file() {
        format!(
            "1 ICON \"{}\"\n",
            icon.display().to_string().replace('\\', "/")
        )
    } else {
        println!(
            "cargo:warning=no {}: grif.exe gets no icon (run `GRIF_WRITE_ICO=1 cargo test icon`)",
            icon.display()
        );
        String::new()
    };

    // `1 VERSIONINFO` and `1 ICON` share the id Windows expects for the application icon.
    let rc = format!(
        r#"#include <winver.h>
{icon_line}1 VERSIONINFO
FILEVERSION {major},{minor},{patch},0
PRODUCTVERSION {major},{minor},{patch},0
FILEOS VOS_NT_WINDOWS32
FILETYPE VFT_APP
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "CompanyName", "Grif contributors"
      VALUE "FileDescription", "Grif"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "grif.exe"
      VALUE "LegalCopyright", "Copyright (c) 2026 Grif contributors. MIT License."
      VALUE "OriginalFilename", "grif.exe"
      VALUE "ProductName", "Grif"
      VALUE "ProductVersion", "{version}"
      VALUE "Comments", "Record a screen region and turn it into a GIF."
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
    );

    let script = out.join("grif.rc");
    std::fs::write(&script, rc).expect("write grif.rc");
    embed_resource::compile(&script, embed_resource::NONE)
        .manifest_optional()
        .expect("compile grif.rc");

    // The same linker flags the release profile wants for a small binary.
    if std::env::var("PROFILE").as_deref() == Ok("release")
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
    {
        println!("cargo:rustc-link-arg=/OPT:REF");
        println!("cargo:rustc-link-arg=/OPT:ICF");
    }
}
