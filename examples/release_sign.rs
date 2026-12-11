//! The release signing key for Grif's update manifest (Ed25519).
//!
//! Installed copies accept a `latest.json` only with a `latest.json.sig` made by this key; the
//! public half is built into the app (`src/update.rs`, `PUBLIC_KEY`). The secret stays on the
//! maintainer's computer, never in the repository.
//!
//! ```powershell
//! cargo run --example release_sign -- keygen            # once: writes the secret, prints the public key
//! cargo run --example release_sign -- sign dist\github\latest.json
//! cargo run --example release_sign -- verify dist\github\latest.json
//! cargo run --example release_sign -- public            # the public key, as Rust bytes
//! ```
//!
//! The secret is read from `GRIF_SIGNING_KEY` (a file path) or, by default,
//! `%APPDATA%\Grif-release\update-signing.key`. Keep a backup: without it, installed copies can
//! no longer be updated.

use std::path::{Path, PathBuf};

use ed25519_compact::{KeyPair, Seed};

fn key_path() -> PathBuf {
    if let Some(path) = std::env::var_os("GRIF_SIGNING_KEY") {
        return PathBuf::from(path);
    }
    let base = std::env::var_os("APPDATA").expect("APPDATA is set");
    PathBuf::from(base)
        .join("Grif-release")
        .join("update-signing.key")
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Result<Vec<u8>, String> {
    let text = text.trim();
    if !text.len().is_multiple_of(2) || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("not hex".into());
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).map_err(|e| e.to_string()))
        .collect()
}

fn load(path: &Path) -> Result<KeyPair, String> {
    let text = std::fs::read_to_string(path).map_err(|e| {
        format!(
            "{}: {e}\nRun `cargo run --example release_sign -- keygen` once, or set GRIF_SIGNING_KEY.",
            path.display()
        )
    })?;
    let seed = unhex(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    let seed = Seed::from_slice(&seed).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(KeyPair::from_seed(seed))
}

fn sig_path(manifest: &Path) -> PathBuf {
    let mut name = manifest.file_name().unwrap_or_default().to_os_string();
    name.push(".sig");
    manifest.with_file_name(name)
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let path = key_path();
    match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["keygen"] => {
            if path.exists() {
                return Err(format!(
                    "{} already exists; refusing to replace a signing key",
                    path.display()
                ));
            }
            let pair = KeyPair::from_seed(Seed::generate());
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            }
            std::fs::write(&path, hex(pair.sk.seed().as_ref()) + "\n")
                .map_err(|e| format!("{}: {e}", path.display()))?;
            println!("secret: {} (back it up; never commit it)", path.display());
            println!("public: {}", hex(pair.pk.as_ref()));
        }
        ["public"] => {
            let pair = load(&path)?;
            let bytes: Vec<String> = pair.pk.iter().map(|b| format!("0x{b:02x}")).collect();
            println!("const PUBLIC_KEY: [u8; 32] = [{}];", bytes.join(", "));
        }
        ["sign", manifest] => {
            let manifest = Path::new(manifest);
            let bytes =
                std::fs::read(manifest).map_err(|e| format!("{}: {e}", manifest.display()))?;
            grif::update::Release::parse(std::str::from_utf8(&bytes).map_err(|e| e.to_string())?)?;
            let pair = load(&path)?;
            let signature = pair.sk.sign(&bytes, None);
            let out = sig_path(manifest);
            std::fs::write(&out, hex(signature.as_ref()) + "\n")
                .map_err(|e| format!("{}: {e}", out.display()))?;
            // The app's own check, with the key built into it.
            grif::update::verify(&bytes, &std::fs::read(&out).map_err(|e| e.to_string())?)
                .map_err(|e| format!("signed, but the app would refuse it: {e}"))?;
            println!("signed: {}", out.display());
        }
        ["verify", manifest] => {
            let manifest = Path::new(manifest);
            let bytes =
                std::fs::read(manifest).map_err(|e| format!("{}: {e}", manifest.display()))?;
            let sig = std::fs::read(sig_path(manifest)).map_err(|e| e.to_string())?;
            grif::update::verify(&bytes, &sig)?;
            println!("valid: {}", manifest.display());
        }
        _ => {
            return Err(
                "usage: release_sign keygen | public | sign <latest.json> | verify <latest.json>"
                    .into(),
            );
        }
    }
    Ok(())
}

fn main() {
    if let Err(e) = run() {
        eprintln!("release_sign: {e}");
        std::process::exit(1);
    }
}
