//! Arquivos de saída: temporário na mesma pasta, publicação com nome único sem sobrescrever,
//! limpeza em erro/cancelamento e recuperação de temporários órfãos.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

const TEMP_PREFIX: &str = ".recorte-";
const TEMP_SUFFIX: &str = ".gif.part";

/// Data/hora local usada no nome do arquivo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

impl Stamp {
    pub fn base_name(&self) -> String {
        format!(
            "recorte-{:04}{:02}{:02}-{:02}{:02}{:02}",
            self.year, self.month, self.day, self.hour, self.minute, self.second
        )
    }
}

/// Arquivo temporário em escrita. Removido no `Drop` se não for publicado.
#[derive(Debug)]
pub struct TempGif {
    path: PathBuf,
    dir: PathBuf,
    published: bool,
}

impl TempGif {
    pub fn create(dir: &Path, unique: u64) -> io::Result<(Self, File)> {
        fs::create_dir_all(dir)?;
        let path = dir.join(format!(
            "{TEMP_PREFIX}{}-{unique}{TEMP_SUFFIX}",
            std::process::id()
        ));
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)?;
        Ok((
            Self {
                path,
                dir: dir.to_path_buf(),
                published: false,
            },
            file,
        ))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Move o temporário para `recorte-<data>.gif` (ou `-2`, `-3`…) sem sobrescrever nada.
    /// O arquivo já deve estar fechado e completo.
    pub fn publish(mut self, stamp: Stamp) -> io::Result<PathBuf> {
        let base = stamp.base_name();
        for n in 1..10_000u32 {
            let name = if n == 1 {
                format!("{base}.gif")
            } else {
                format!("{base}-{n}.gif")
            };
            let target = self.dir.join(name);
            // Reserva o nome atomicamente; se existir, tenta o próximo.
            match OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&target)
            {
                Ok(reserved) => drop(reserved),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
            // Substitui apenas a reserva vazia que acabamos de criar.
            if let Err(e) = fs::rename(&self.path, &target) {
                let _ = fs::remove_file(&target);
                return Err(e);
            }
            self.published = true;
            return Ok(target);
        }
        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "nenhum nome livre para o GIF",
        ))
    }
}

impl Drop for TempGif {
    fn drop(&mut self) {
        if !self.published {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// Remove temporários deixados por execuções interrompidas. Devolve quantos removeu.
pub fn clean_orphans(dir: &Path) -> usize {
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .filter(|e| {
            let name = e.file_name();
            let name = name.to_string_lossy();
            name.starts_with(TEMP_PREFIX) && name.ends_with(TEMP_SUFFIX)
        })
        .filter(|e| fs::remove_file(e.path()).is_ok())
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn tmpdir(name: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("recorte-gif-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    const STAMP: Stamp = Stamp {
        year: 2026,
        month: 11,
        day: 10,
        hour: 9,
        minute: 5,
        second: 3,
    };

    #[test]
    fn publica_com_nome_unico_sem_sobrescrever() {
        let d = tmpdir("unico");
        fs::write(d.join("recorte-20261110-090503.gif"), b"antigo").unwrap();
        let (t, mut f) = TempGif::create(&d, 1).unwrap();
        f.write_all(b"novo").unwrap();
        drop(f);
        let p = t.publish(STAMP).unwrap();
        assert_eq!(p.file_name().unwrap(), "recorte-20261110-090503-2.gif");
        assert_eq!(fs::read(&p).unwrap(), b"novo");
        assert_eq!(
            fs::read(d.join("recorte-20261110-090503.gif")).unwrap(),
            b"antigo"
        );
        assert_eq!(clean_orphans(&d), 0, "nenhum temporário sobra");
    }

    #[test]
    fn temporario_nao_publicado_e_removido() {
        let d = tmpdir("cancel");
        let (t, f) = TempGif::create(&d, 7).unwrap();
        let path = t.path().to_path_buf();
        drop(f);
        assert!(path.exists());
        drop(t);
        assert!(!path.exists());
        assert_eq!(fs::read_dir(&d).unwrap().count(), 0);
    }

    #[test]
    fn orfaos_sao_limpos_e_outros_arquivos_preservados() {
        let d = tmpdir("orfaos");
        fs::write(d.join(".recorte-1-2.gif.part"), b"x").unwrap();
        fs::write(d.join("meu.gif"), b"y").unwrap();
        assert_eq!(clean_orphans(&d), 1);
        assert!(d.join("meu.gif").exists());
    }

    #[test]
    fn falha_ao_criar_em_pasta_invalida_e_reportada() {
        let d = tmpdir("invalida");
        let arquivo = d.join("nao-e-pasta");
        fs::write(&arquivo, b"").unwrap();
        assert!(TempGif::create(&arquivo, 1).is_err());
    }
}
