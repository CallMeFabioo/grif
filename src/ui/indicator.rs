//! Indicador de gravação: overlay não ativável, excluído da captura, com tempo e botão Parar.

use std::time::{Duration, Instant};

use rune::tok::type_;
use rune::{Color, Cursor, Cx, El, Tx, el, row, text};

use super::selector::Sink;
use crate::geometry::MonitorGeometry;
use crate::session::{Event, SessionId, Target};

pub const SIZE: (f32, f32) = (190.0, 40.0);

pub struct Indicator {
    pub id: Option<SessionId>,
    pub started: Option<Instant>,
    pub shown_secs: u64,
    pub sink: Sink,
}

impl Indicator {
    pub fn new(sink: Sink) -> Self {
        Self {
            id: None,
            started: None,
            shown_secs: 0,
            sink,
        }
    }

    pub fn start(&mut self, id: SessionId) {
        self.id = Some(id);
        self.started = Some(Instant::now());
        self.shown_secs = 0;
    }

    pub fn stop(&mut self) {
        if let Some(id) = self.id.take() {
            (self.sink)(Event::StopRequested { id });
        }
    }
}

/// Atualiza o relógio uma vez por segundo enquanto grava.
pub fn poll(s: &mut Indicator, _: f64, tx: &mut Tx) -> bool {
    let Some(started) = s.started.filter(|_| s.id.is_some()) else {
        return false;
    };
    let secs = started.elapsed().as_secs();
    tx.wake_after(Duration::from_millis(250));
    let changed = secs != s.shown_secs;
    s.shown_secs = secs;
    changed
}

pub fn view(s: &Indicator, _: &mut Cx<Indicator>) -> El {
    let red = Color {
        r: 0.92,
        g: 0.2,
        b: 0.2,
        a: 1.0,
    };
    let clock = format!("{:02}:{:02}", s.shown_secs / 60, s.shown_secs % 60);
    let stop = el()
        .key("stop")
        .hit()
        .role("button")
        .label("Parar gravação")
        .cursor(Cursor::Pointer)
        .px(12.0)
        .py(6.0)
        .radius(8.0)
        .fill(red)
        .child(text("■ Parar").font(type_::TITLE).color(Color::WHITE))
        .on_press(|s: &mut Indicator| s.stop());
    row()
        .key("pill")
        .w_full()
        .h_full()
        .px(10.0)
        .gap(10.0)
        .center_y()
        .radius(12.0)
        .fill(Color::BLACK.alpha(0.82))
        .child(el().size(10.0, 10.0).radius(5.0).fill(red))
        .child(text(clock).font(type_::TITLE).color(Color::WHITE))
        .child(el().grow(1.0))
        .child(stop)
}

/// Posição do indicador em pontos locais ao monitor: abaixo da seleção, ou acima,
/// ou dentro do canto superior (ele é excluído da captura, mas evitamos cobrir a área).
pub fn placement(target: &Target) -> [f32; 4] {
    place(&target.monitor, target.monitor.to_logical(target.rect))
}

fn place(m: &MonitorGeometry, [x, y, w, h]: [f32; 4]) -> [f32; 4] {
    let screen_w = (f64::from(m.size.0) / m.scale) as f32;
    let screen_h = (f64::from(m.size.1) / m.scale) as f32;
    let (iw, ih) = SIZE;
    let gap = 8.0;
    let ix = (x + w - iw).clamp(0.0, (screen_w - iw).max(0.0));
    let iy = if y + h + gap + ih <= screen_h {
        y + h + gap
    } else if y - gap - ih >= 0.0 {
        y - gap - ih
    } else {
        (y + gap).min(screen_h - ih)
    };
    [ix, iy, iw, ih]
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};
    use std::sync::{Arc, Mutex};

    const M: MonitorGeometry = MonitorGeometry {
        origin: (0, 0),
        size: (1920, 1080),
        scale: 1.0,
    };

    #[test]
    fn indicador_fica_fora_da_selecao_quando_ha_espaco() {
        let r = place(&M, [100.0, 100.0, 400.0, 300.0]);
        assert_eq!(r, [310.0, 408.0, 190.0, 40.0], "abaixo");
        let r = place(&M, [100.0, 700.0, 400.0, 370.0]);
        assert_eq!(r[1], 700.0 - 8.0 - 40.0, "acima");
        let r = place(&M, [0.0, 0.0, 1920.0, 1080.0]);
        assert_eq!(r[1], 8.0, "tela cheia: dentro, no topo");
    }

    #[test]
    fn botao_parar_envia_evento_uma_unica_vez() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let e2 = events.clone();
        let mut s = Indicator::new(Arc::new(move |e| e2.lock().unwrap().push(e)));
        s.start(SessionId(3));
        let env = Env {
            system_dark: true,
            scale: 1.0,
        };
        let mut rt = Runtime::new(s, view, SIZE, env);
        rt.frame(0.0);
        let (x, y) = rt.find("stop").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.1);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.2);
        assert_eq!(
            *events.lock().unwrap(),
            vec![Event::StopRequested { id: SessionId(3) }]
        );
    }
}
