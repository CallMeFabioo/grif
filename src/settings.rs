//! Configurações do usuário.

use std::path::PathBuf;

/// `%USERPROFILE%\Videos\Recorte GIF`.
pub fn default_output_dir() -> PathBuf {
    let home = std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    home.join("Videos").join("Recorte GIF")
}
