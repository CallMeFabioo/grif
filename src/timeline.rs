//! Linha do tempo da gravação: transforma frames com timestamp em frames GIF com duração.
//!
//! - Um frame fica pendente até se conhecer sua duração (chegada do próximo ou parada).
//! - Durações derivam de fronteiras absolutas em centésimos (`round(fim) - round(início)`),
//!   então o arredondamento não acumula erro ao longo da gravação.
//! - Frames que chegam antes do intervalo mínimo substituem o conteúdo do pendente
//!   sem mover seu início: o GIF mostra sempre o conteúdo mais recente e o tempo total é preservado.
//! - O primeiro frame começa em zero e o último dura até o instante da parada,
//!   inclusive em tela estática (sem frames novos).

use std::time::Duration;

/// Navegadores tratam atrasos de 0–1 cs como 10 cs; 2 cs é o menor atraso respeitado.
pub const MIN_DELAY_CS: u64 = 2;

/// Um frame pronto para codificar, com sua duração em centésimos de segundo.
#[derive(Debug, PartialEq)]
pub struct Timed<F> {
    pub frame: F,
    pub delay_cs: u16,
    /// Início em centésimos desde o começo da gravação (para devolver com [`Timeline::reclaim`]).
    pub start_cs: u64,
}

#[derive(Debug)]
pub struct Timeline<F> {
    min_interval_cs: u64,
    pending: Option<(F, u64)>,
    /// Frames cujo conteúdo foi substituído por um mais novo (coalescidos).
    pub coalesced: u64,
}

fn to_cs(t: Duration) -> u64 {
    // Arredonda para o centésimo mais próximo.
    ((t.as_micros() + 5_000) / 10_000) as u64
}

impl<F> Timeline<F> {
    /// `fps` define o intervalo mínimo entre frames emitidos.
    pub fn new(fps: u32) -> Self {
        let fps = u64::from(fps.clamp(1, 50));
        let min_interval_cs = (100 / fps).max(MIN_DELAY_CS);
        Self {
            min_interval_cs,
            pending: None,
            coalesced: 0,
        }
    }

    /// Recebe um frame com tempo `t` relativo ao início da gravação.
    /// Devolve o frame anterior, já com duração, quando ele se completa.
    pub fn push(&mut self, frame: F, t: Duration) -> Option<Timed<F>> {
        let now = to_cs(t);
        match self.pending.take() {
            None => {
                self.pending = Some((frame, 0));
                None
            }
            Some((old, start)) => {
                if now < start + self.min_interval_cs {
                    self.coalesced += 1;
                    self.pending = Some((frame, start));
                    None
                } else {
                    self.pending = Some((frame, now));
                    Some(timed(old, start, now))
                }
            }
        }
    }

    /// Verdadeiro se `frame` é idêntico ao pendente: pode ser ignorado sem perder tempo,
    /// pois o pendente continua valendo até a próxima mudança.
    pub fn same_as_pending(&self, frame: &F) -> bool
    where
        F: PartialEq,
    {
        self.pending.as_ref().is_some_and(|(p, _)| p == frame)
    }

    /// Devolve um frame emitido que não pôde ser entregue (fila cheia): o pendente atual
    /// passa a começar onde ele começava, preservando a duração total.
    pub fn reclaim(&mut self, emitted: Timed<F>) {
        self.coalesced += 1;
        if let Some((_, start)) = self.pending.as_mut() {
            *start = emitted.start_cs;
        }
    }

    /// Encerra no instante `stop`: o pendente dura até lá (mínimo de [`MIN_DELAY_CS`]).
    pub fn finish(self, stop: Duration) -> Option<Timed<F>> {
        let (frame, start) = self.pending?;
        let end = to_cs(stop).max(start + MIN_DELAY_CS);
        Some(timed(frame, start, end))
    }
}

fn timed<F>(frame: F, start: u64, end: u64) -> Timed<F> {
    Timed {
        frame,
        delay_cs: (end - start).min(u64::from(u16::MAX)) as u16,
        start_cs: start,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(v: u64) -> Duration {
        Duration::from_millis(v)
    }

    fn run(fps: u32, frames: &[u64], stop: u64) -> Vec<(u32, u16)> {
        let mut tl = Timeline::new(fps);
        let mut out = Vec::new();
        for (i, &t) in frames.iter().enumerate() {
            if let Some(d) = tl.push(i as u32, ms(t)) {
                out.push((d.frame, d.delay_cs));
            }
        }
        if let Some(d) = tl.finish(ms(stop)) {
            out.push((d.frame, d.delay_cs));
        }
        out
    }

    fn total(v: &[(u32, u16)]) -> u64 {
        v.iter().map(|x| u64::from(x.1)).sum()
    }

    #[test]
    fn tela_estatica_dura_ate_a_parada() {
        // Um único frame e 2,5 s sem mudanças: o GIF dura 2,5 s.
        let out = run(15, &[30], 2500);
        assert_eq!(out, vec![(0, 250)]);
    }

    #[test]
    fn primeiro_frame_comeca_em_zero_e_ultimo_vai_ate_a_parada() {
        let out = run(15, &[40, 500, 1000], 3000);
        assert_eq!(out, vec![(0, 50), (1, 50), (2, 200)]);
        assert_eq!(total(&out), 300);
    }

    #[test]
    fn timestamps_irregulares_nao_acumulam_erro_de_arredondamento() {
        // 1000 frames a cada 66,6 ms.
        let frames: Vec<u64> = (0..1000).map(|i| i * 666 / 10).collect();
        let stop = 1000 * 666 / 10;
        let out = run(15, &frames, stop);
        assert_eq!(total(&out), (stop + 5) / 10);
        assert!(out.iter().all(|f| f.1 == 6 || f.1 == 7));
    }

    #[test]
    fn frames_rapidos_sao_coalescidos_mostrando_o_conteudo_mais_recente() {
        // 60 Hz com limite de 15 fps: a duração total é preservada
        // e o conteúdo final (último frame) aparece.
        let frames: Vec<u64> = (0..60).map(|i| i * 1000 / 60).collect();
        let out = run(15, &frames, 1000);
        assert_eq!(total(&out), 100);
        assert_eq!(out.last().unwrap().0, 59);
        assert!(out.len() <= 16, "no máximo ~15 fps: {}", out.len());
        assert!(out.iter().all(|f| u64::from(f.1) >= MIN_DELAY_CS));
    }

    #[test]
    fn parada_imediata_ainda_gera_um_frame_valido() {
        let out = run(15, &[0], 0);
        assert_eq!(out, vec![(0, MIN_DELAY_CS as u16)]);
        assert_eq!(run(15, &[], 1000), vec![]);
    }

    #[test]
    fn frame_devolvido_por_fila_cheia_estende_o_pendente() {
        let mut tl = Timeline::new(15);
        assert!(tl.push("a", ms(0)).is_none());
        let a = tl.push("b", ms(100)).unwrap();
        assert_eq!(a.delay_cs, 10);
        tl.reclaim(a);
        let b = tl.push("c", ms(300)).unwrap();
        assert_eq!((b.frame, b.start_cs, b.delay_cs), ("b", 0, 30));
        let c = tl.finish(ms(400)).unwrap();
        assert_eq!((c.frame, c.delay_cs), ("c", 10));
        assert_eq!(tl_coalesced_example(), 1);
    }

    #[test]
    fn frame_identico_ao_pendente_e_detectado() {
        let mut tl = Timeline::new(15);
        assert!(!tl.same_as_pending(&1));
        tl.push(1, ms(0));
        assert!(tl.same_as_pending(&1));
        assert!(!tl.same_as_pending(&2));
    }

    fn tl_coalesced_example() -> u64 {
        let mut tl = Timeline::new(15);
        tl.push(1, ms(0));
        let e = tl.push(2, ms(200)).unwrap();
        tl.reclaim(e);
        tl.coalesced
    }
}
