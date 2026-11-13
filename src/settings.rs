//! Configurações do usuário, em JSON local (`%APPDATA%\Grif\config.json`).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Atalho global no formato do Rune, por exemplo `ctrl+alt+g`.
    pub atalho: String,
    pub fps: u32,
    pub cursor: bool,
    pub pasta: PathBuf,
    pub duracao_max_s: u32,
    pub largura_max: u32,
    pub altura_max: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            atalho: "ctrl+alt+g".into(),
            fps: 15,
            cursor: true,
            pasta: default_output_dir(),
            duracao_max_s: 60,
            largura_max: 1920,
            altura_max: 1200,
        }
    }
}

impl Settings {
    /// Valores fora dos limites voltam ao padrão.
    pub fn sanitized(mut self) -> Self {
        let d = Self::default();
        if !(1..=50).contains(&self.fps) {
            self.fps = d.fps;
        }
        if !(1..=600).contains(&self.duracao_max_s) {
            self.duracao_max_s = d.duracao_max_s;
        }
        if !(16..=7680).contains(&self.largura_max) {
            self.largura_max = d.largura_max;
        }
        if !(16..=4320).contains(&self.altura_max) {
            self.altura_max = d.altura_max;
        }
        if self.atalho.trim().is_empty() {
            self.atalho = d.atalho;
        }
        if self.pasta.as_os_str().is_empty() {
            self.pasta = d.pasta;
        }
        self
    }

    /// Lê o arquivo; se não existir, cria com os padrões. Erro de leitura devolve os padrões
    /// e a mensagem, sem sobrescrever o arquivo do usuário.
    pub fn load_or_create(path: &Path) -> (Self, Option<String>) {
        match std::fs::read_to_string(path) {
            Ok(text) => match serde_json::from_str::<Self>(&text) {
                Ok(s) => (s.sanitized(), None),
                Err(e) => (
                    Self::default(),
                    Some(format!("configuração inválida em {}: {e}", path.display())),
                ),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let s = Self::default();
                let err = s.save(path).err();
                (s, err)
            }
            Err(e) => (
                Self::default(),
                Some(format!("não foi possível ler {}: {e}", path.display())),
            ),
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let err =
            |e: &dyn std::fmt::Display| format!("não foi possível salvar {}: {e}", path.display());
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| err(&e))?;
        }
        let text = serde_json::to_string_pretty(self).map_err(|e| err(&e))?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, text).map_err(|e| err(&e))?;
        std::fs::rename(&tmp, path).map_err(|e| err(&e))
    }
}

/// `%USERPROFILE%\Videos\Grif`.
pub fn default_output_dir() -> PathBuf {
    let home = std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    home.join("Videos").join("Grif")
}

/// `%APPDATA%\Grif\config.json`, ou `GRIF_CONFIG` (usado nos testes ponta a ponta).
pub fn config_path() -> PathBuf {
    if let Some(p) = std::env::var_os("GRIF_CONFIG") {
        return PathBuf::from(p);
    }
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let path = base.join("Grif").join("config.json");
    // Preserva configurações e pasta de saída de instalações anteriores.
    let legacy = base.join("Recorte GIF").join("config.json");
    if !path.exists() && legacy.exists() {
        return legacy;
    }
    path
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("grif-cfg-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d.join("config.json")
    }

    #[test]
    fn cria_padroes_e_le_de_volta() {
        let p = tmp("ida-volta");
        let (s, err) = Settings::load_or_create(&p);
        assert!(err.is_none());
        assert!(p.exists());
        let mut changed = s.clone();
        changed.fps = 10;
        changed.atalho = "ctrl+shift+f9".into();
        changed.save(&p).unwrap();
        assert_eq!(Settings::load_or_create(&p).0, changed);
    }

    #[test]
    fn campos_ausentes_ou_invalidos_usam_padroes() {
        let p = tmp("parcial");
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, r#"{"fps": 999, "cursor": false}"#).unwrap();
        let (s, err) = Settings::load_or_create(&p);
        assert!(err.is_none());
        assert_eq!(s.fps, 15);
        assert!(!s.cursor);
        assert_eq!(s.atalho, "ctrl+alt+g");
    }

    #[test]
    fn json_corrompido_nao_e_sobrescrito() {
        let p = tmp("corrompido");
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, "{ isso não é json").unwrap();
        let (s, err) = Settings::load_or_create(&p);
        assert!(err.is_some());
        assert_eq!(s, Settings::default());
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "{ isso não é json");
    }
}
