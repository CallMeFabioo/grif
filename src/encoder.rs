//! Codificação GIF em worker próprio, alimentado por uma fila limitada.
//!
//! A fila tem capacidade calculada pelo orçamento de bytes: nunca há mais que
//! `budget` bytes de frames RGBA aguardando codificação.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::thread::{self, JoinHandle};

use crate::timeline::Timed;

/// Pixels RGBA próprios (já recortados), sem stride.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RgbaFrame {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

impl RgbaFrame {
    pub fn bytes(&self) -> usize {
        self.data.len()
    }
}

/// Capacidade da fila em frames: cabe no orçamento, entre 1 e `max_frames`.
pub fn queue_capacity(frame_bytes: usize, budget: usize, max_frames: usize) -> usize {
    (budget / frame_bytes.max(1)).clamp(1, max_frames.max(1))
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct EncodeStats {
    pub frames: u64,
    pub total_cs: u64,
}

pub struct EncoderWorker {
    pub tx: SyncSender<Timed<RgbaFrame>>,
    handle: JoinHandle<Result<EncodeStats, String>>,
}

impl EncoderWorker {
    /// Inicia o worker escrevendo em `file`. `speed` vai de 1 (melhor) a 30 (mais rápido).
    pub fn spawn(file: File, width: u32, height: u32, capacity: usize, speed: i32) -> Self {
        let (tx, rx) = mpsc::sync_channel(capacity);
        let handle = thread::Builder::new()
            .name("recorte-gif-encoder".into())
            .spawn(move || encode(rx, file, width, height, speed))
            .expect("criar thread do encoder");
        Self { tx, handle }
    }

    /// Fecha a fila e espera o arquivo ficar completo (trailer escrito e dados no disco).
    pub fn finish(self) -> Result<EncodeStats, String> {
        drop(self.tx);
        self.handle
            .join()
            .map_err(|_| "o encoder GIF entrou em pânico".to_string())?
    }
}

fn encode(
    rx: Receiver<Timed<RgbaFrame>>,
    file: File,
    width: u32,
    height: u32,
    speed: i32,
) -> Result<EncodeStats, String> {
    let (w, h) = (
        u16::try_from(width).map_err(|_| "largura excede o limite do GIF")?,
        u16::try_from(height).map_err(|_| "altura excede o limite do GIF")?,
    );
    let err = |e: gif::EncodingError| format!("erro ao escrever o GIF: {e}");
    let mut enc = gif::Encoder::new(BufWriter::new(file), w, h, &[]).map_err(err)?;
    enc.set_repeat(gif::Repeat::Infinite).map_err(err)?;
    let mut stats = EncodeStats::default();
    for Timed {
        mut frame,
        delay_cs,
        ..
    } in rx
    {
        if frame.width != width || frame.height != height {
            return Err(format!(
                "frame {}×{} difere do GIF {width}×{height}",
                frame.width, frame.height
            ));
        }
        let mut f = gif::Frame::from_rgba_speed(w, h, &mut frame.data, speed.clamp(1, 30));
        f.delay = delay_cs;
        f.dispose = gif::DisposalMethod::Keep;
        enc.write_frame(&f).map_err(err)?;
        stats.frames += 1;
        stats.total_cs += u64::from(delay_cs);
    }
    if stats.frames == 0 {
        return Err("nenhum frame foi capturado".into());
    }
    let mut out = enc.into_inner().map_err(err)?;
    out.flush()
        .map_err(|e| format!("erro ao gravar o GIF: {e}"))?;
    let file = out
        .into_inner()
        .map_err(|e| format!("erro ao gravar o GIF: {e}"))?;
    file.sync_all()
        .map_err(|e| format!("erro ao gravar o GIF: {e}"))?;
    Ok(stats)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: u32, h: u32, rgb: [u8; 3]) -> RgbaFrame {
        let data = (0..w * h)
            .flat_map(|_| [rgb[0], rgb[1], rgb[2], 255])
            .collect();
        RgbaFrame {
            width: w,
            height: h,
            data,
        }
    }

    pub(crate) fn decode(path: &std::path::Path) -> Vec<(u16, Vec<u8>, (u16, u16))> {
        let mut opts = gif::DecodeOptions::new();
        opts.set_color_output(gif::ColorOutput::RGBA);
        let mut d = opts.read_info(File::open(path).unwrap()).unwrap();
        let mut out = Vec::new();
        while let Some(f) = d.read_next_frame().unwrap() {
            out.push((f.delay, f.buffer.to_vec(), (f.width, f.height)));
        }
        out
    }

    #[test]
    fn capacidade_respeita_orcamento_de_bytes() {
        let frame = 1920 * 1200 * 4;
        assert_eq!(queue_capacity(frame, 64 << 20, 8), 7);
        assert_eq!(queue_capacity(100, 64 << 20, 8), 8);
        assert_eq!(queue_capacity(usize::MAX, 64 << 20, 8), 1);
    }

    #[test]
    fn gif_gerado_tem_cores_duracao_e_dimensoes_corretas() {
        let path = std::env::temp_dir().join(format!("recorte-enc-{}.gif", std::process::id()));
        let file = File::create(&path).unwrap();
        let w = EncoderWorker::spawn(file, 40, 30, 2, 10);
        let colors = [[255, 0, 0], [0, 255, 0], [0, 0, 255]];
        for (i, c) in colors.iter().enumerate() {
            w.tx.send(Timed {
                frame: solid(40, 30, *c),
                delay_cs: 50 + i as u16,
                start_cs: 0,
            })
            .unwrap();
        }
        let stats = w.finish().unwrap();
        assert_eq!(
            stats,
            EncodeStats {
                frames: 3,
                total_cs: 153
            }
        );
        let frames = decode(&path);
        assert_eq!(frames.len(), 3);
        for (i, (delay, px, size)) in frames.iter().enumerate() {
            assert_eq!(*size, (40, 30));
            assert_eq!(*delay, 50 + i as u16);
            let c = colors[i];
            let diff = (0..3)
                .map(|k| (i32::from(px[k]) - i32::from(c[k])).abs())
                .max();
            assert!(diff.unwrap() <= 8, "frame {i}: {:?} vs {c:?}", &px[..4]);
        }
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn gravacao_sem_frames_e_erro() {
        let path = std::env::temp_dir().join(format!("recorte-enc0-{}.gif", std::process::id()));
        let w = EncoderWorker::spawn(File::create(&path).unwrap(), 10, 10, 1, 10);
        assert!(w.finish().is_err());
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn frame_de_tamanho_errado_e_rejeitado() {
        let path = std::env::temp_dir().join(format!("recorte-enc1-{}.gif", std::process::id()));
        let w = EncoderWorker::spawn(File::create(&path).unwrap(), 10, 10, 1, 10);
        let _ = w.tx.send(Timed {
            frame: solid(5, 5, [0, 0, 0]),
            delay_cs: 10,
            start_cs: 0,
        });
        assert!(w.finish().is_err());
        std::fs::remove_file(&path).unwrap();
    }
}
