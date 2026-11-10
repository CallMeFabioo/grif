//! Pipeline de uma gravação: timeline → fila limitada → encoder → temporário → publicação.
//!
//! Independe da fonte dos frames: a captura Windows alimenta `push`, os testes usam frames sintéticos.
//! `push` nunca bloqueia: com a fila cheia o frame é coalescido (reduz FPS, preserva a duração).

use std::path::{Path, PathBuf};
use std::sync::mpsc::TrySendError;
use std::time::Duration;

use crate::encoder::{EncodeStats, EncoderWorker, RgbaFrame, queue_capacity};
use crate::output::{Stamp, TempGif};
use crate::timeline::Timeline;

#[derive(Clone, Copy, Debug)]
pub struct PipelineConfig {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    /// Orçamento de bytes da fila entre captura e encoder.
    pub queue_budget: usize,
    pub queue_max_frames: usize,
    /// Velocidade do quantizador NeuQuant (1 melhor … 30 mais rápido).
    pub quantizer_speed: i32,
}

impl PipelineConfig {
    pub fn new(width: u32, height: u32, fps: u32) -> Self {
        Self {
            width,
            height,
            fps,
            queue_budget: 64 << 20,
            queue_max_frames: 8,
            quantizer_speed: 10,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finished {
    pub path: PathBuf,
    pub stats: EncodeStats,
    pub coalesced: u64,
}

pub struct Pipeline {
    timeline: Timeline<RgbaFrame>,
    // Option para permitir finalizar/cancelar a partir de `Drop`.
    encoder: Option<EncoderWorker>,
    temp: Option<TempGif>,
    failed: Option<String>,
    duplicates: u64,
}

impl Pipeline {
    pub fn new(dir: &Path, unique: u64, cfg: PipelineConfig) -> Result<Self, String> {
        let (temp, file) = TempGif::create(dir, unique)
            .map_err(|e| format!("não foi possível criar o arquivo em {}: {e}", dir.display()))?;
        let frame_bytes = cfg.width as usize * cfg.height as usize * 4;
        let capacity = queue_capacity(frame_bytes, cfg.queue_budget, cfg.queue_max_frames);
        let encoder =
            EncoderWorker::spawn(file, cfg.width, cfg.height, capacity, cfg.quantizer_speed);
        Ok(Self {
            timeline: Timeline::new(cfg.fps),
            encoder: Some(encoder),
            temp: Some(temp),
            failed: None,
            duplicates: 0,
        })
    }

    /// Recebe um frame com tempo relativo ao início. Não bloqueia.
    pub fn push(&mut self, frame: RgbaFrame, t: Duration) -> Result<(), String> {
        if let Some(e) = &self.failed {
            return Err(e.clone());
        }
        // Conteúdo repetido (outra parte do monitor mudou): o pendente segue valendo.
        if self.timeline.same_as_pending(&frame) {
            self.duplicates += 1;
            return Ok(());
        }
        let Some(done) = self.timeline.push(frame, t) else {
            return Ok(());
        };
        let Some(enc) = &self.encoder else {
            return Err("pipeline encerrado".into());
        };
        match enc.tx.try_send(done) {
            Ok(()) => Ok(()),
            Err(TrySendError::Full(done)) => {
                self.timeline.reclaim(done);
                Ok(())
            }
            Err(TrySendError::Disconnected(_)) => {
                let msg = "o encoder GIF parou inesperadamente".to_string();
                self.failed = Some(msg.clone());
                Err(msg)
            }
        }
    }

    /// Encerra no instante `stop` (relativo ao início), espera o encoder e publica o GIF.
    pub fn finish(mut self, stop: Duration, stamp: Stamp) -> Result<Finished, String> {
        let encoder = self.encoder.take().ok_or("pipeline encerrado")?;
        let temp = self.temp.take().ok_or("pipeline encerrado")?;
        let timeline = std::mem::replace(&mut self.timeline, Timeline::new(1));
        let coalesced = timeline.coalesced + self.duplicates;
        if let Some(last) = timeline.finish(stop) {
            // Bloqueia: estamos fora da captura e da interface.
            let _ = encoder.tx.send(last);
        }
        let stats = encoder.finish()?;
        if let Some(e) = self.failed.take() {
            return Err(e);
        }
        let path = temp
            .publish(stamp)
            .map_err(|e| format!("não foi possível salvar o GIF: {e}"))?;
        Ok(Finished {
            path,
            stats,
            coalesced,
        })
    }

    pub fn temp_path(&self) -> Option<&Path> {
        self.temp.as_ref().map(|t| t.path())
    }
}

impl Drop for Pipeline {
    /// Cancelamento: fecha o encoder (liberando o arquivo) antes de remover o temporário.
    fn drop(&mut self) {
        if let Some(enc) = self.encoder.take() {
            let _ = enc.finish();
        }
        self.temp.take();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("recorte-pipe-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        d
    }

    fn frame(v: u8) -> RgbaFrame {
        RgbaFrame {
            width: 16,
            height: 8,
            data: (0..16 * 8).flat_map(|_| [v, v, v, 255]).collect(),
        }
    }

    const STAMP: Stamp = Stamp {
        year: 2026,
        month: 1,
        day: 2,
        hour: 3,
        minute: 4,
        second: 5,
    };

    fn decode(path: &Path) -> Vec<(u16, u8)> {
        let mut opts = gif::DecodeOptions::new();
        opts.set_color_output(gif::ColorOutput::RGBA);
        let mut d = opts.read_info(fs::File::open(path).unwrap()).unwrap();
        let mut out = Vec::new();
        while let Some(f) = d.read_next_frame().unwrap() {
            out.push((f.delay, f.buffer[0]));
        }
        out
    }

    #[test]
    fn duracao_do_gif_e_a_duracao_real_incluindo_trecho_estatico() {
        let d = dir("dur");
        let mut p = Pipeline::new(&d, 1, PipelineConfig::new(16, 8, 15)).unwrap();
        p.push(frame(0), Duration::from_millis(10)).unwrap();
        p.push(frame(100), Duration::from_millis(500)).unwrap();
        p.push(frame(200), Duration::from_millis(1000)).unwrap();
        // 2 s de tela parada até a parada.
        let done = p.finish(Duration::from_millis(3000), STAMP).unwrap();
        assert_eq!(done.stats.total_cs, 300);
        let frames = decode(&done.path);
        assert_eq!(frames.iter().map(|f| u32::from(f.0)).sum::<u32>(), 300);
        assert_eq!(frames.len(), 3);
        assert_eq!(frames[2].0, 200, "último frame cobre o trecho estático");
        assert!(frames[2].1 >= 195, "conteúdo final presente");
        assert_eq!(
            fs::read_dir(&d).unwrap().count(),
            1,
            "só o GIF publicado, sem temporários"
        );
    }

    #[test]
    fn frames_repetidos_nao_viram_frames_novos_mas_mantem_o_tempo() {
        let d = dir("dup");
        let mut p = Pipeline::new(&d, 1, PipelineConfig::new(16, 8, 15)).unwrap();
        for i in 0..20 {
            p.push(frame(7), Duration::from_millis(i * 100)).unwrap();
        }
        let done = p.finish(Duration::from_millis(2500), STAMP).unwrap();
        assert_eq!(done.stats.frames, 1);
        assert_eq!(done.stats.total_cs, 250);
    }

    #[test]
    fn cancelar_remove_o_temporario() {
        let d = dir("cancel");
        let mut p = Pipeline::new(&d, 1, PipelineConfig::new(16, 8, 15)).unwrap();
        p.push(frame(1), Duration::ZERO).unwrap();
        let tmp = p.temp_path().unwrap().to_path_buf();
        assert!(tmp.exists());
        drop(p);
        assert!(!tmp.exists());
        assert_eq!(fs::read_dir(&d).unwrap().count(), 0);
    }

    #[test]
    fn fila_saturada_nao_bloqueia_e_preserva_a_duracao() {
        let d = dir("sat");
        let mut cfg = PipelineConfig::new(16, 8, 50);
        cfg.queue_max_frames = 1;
        let mut p = Pipeline::new(&d, 1, cfg).unwrap();
        // 2000 frames em sequência sem pausa: push nunca bloqueia.
        let t0 = std::time::Instant::now();
        for i in 0..2000u64 {
            p.push(frame((i % 250) as u8), Duration::from_millis(i * 20))
                .unwrap();
        }
        assert!(t0.elapsed() < Duration::from_secs(5));
        let done = p.finish(Duration::from_millis(40_000), STAMP).unwrap();
        assert_eq!(done.stats.total_cs, 4000);
        assert!(done.stats.frames <= 2000);
    }
}
