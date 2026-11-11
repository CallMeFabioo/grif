//! Indicador de gravação: overlay não ativável e excluído da captura que cobre a área gravada.
//! Desenha a moldura da seleção (para ver o recorte enquanto grava) e a pílula com tempo e
//! botão Parar. Só o botão recebe cliques (`OverlayInput::Regions` + `.hit()`); o resto do
//! overlay deixa o mouse passar para os aplicativos embaixo.

use std::time::{Duration, Instant};

use rune::tok::type_;
use rune::{Color, Cursor, Cx, El, Tx, el, row, text};

use super::selector::Sink;
use crate::geometry::MonitorGeometry;
use crate::session::{Event, SessionId, Target};

/// Tamanho da pílula (tempo + Parar), em pontos.
pub const PILL: (f32, f32) = (270.0, 40.0);
/// Espessura da moldura, desenhada por fora da área gravada.
pub const BORDER: f32 = 2.0;

const RED: Color = Color {
    r: 0.92,
    g: 0.2,
    b: 0.2,
    a: 1.0,
};

/// Onde fica o overlay no monitor e, dentro dele, a moldura e a pílula (pontos lógicos).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    /// Retângulo do overlay, local ao monitor.
    pub window: [f32; 4],
    /// Moldura (seleção expandida por `BORDER`), local ao overlay.
    pub frame: [f32; 4],
    /// Canto superior esquerdo da pílula, local ao overlay.
    pub pill: [f32; 2],
}

pub struct Indicator {
    pub id: Option<SessionId>,
    pub started: Option<Instant>,
    pub shown_secs: u64,
    pub layout: Layout,
    pub sink: Sink,
}

impl Indicator {
    pub fn new(sink: Sink) -> Self {
        Self {
            id: None,
            started: None,
            shown_secs: 0,
            layout: Layout {
                window: [0.0, 0.0, PILL.0, PILL.1],
                frame: [0.0; 4],
                pill: [0.0, 0.0],
            },
            sink,
        }
    }

    pub fn start(&mut self, id: SessionId, layout: Layout) {
        self.id = Some(id);
        self.started = Some(Instant::now());
        self.shown_secs = 0;
        self.layout = layout;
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

fn pill(s: &Indicator) -> El {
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
        .fill(RED)
        .child(text("■ Parar").font(type_::TITLE).color(Color::WHITE))
        .on_press(|s: &mut Indicator| s.stop());
    let [x, y] = s.layout.pill;
    row()
        .key("pill")
        .absolute(x, y)
        .size(PILL.0, PILL.1)
        .px(10.0)
        .gap(10.0)
        .center_y()
        .radius(12.0)
        .fill(Color::BLACK.alpha(0.82))
        .child(el().size(10.0, 10.0).radius(5.0).fill(RED))
        .child(text(clock).font(type_::TITLE).color(Color::WHITE))
        .child(el().grow(1.0))
        .child(
            text("Esc cancela")
                .key("esc-hint")
                .font(type_::LABEL)
                .color(Color::WHITE.alpha(0.6)),
        )
        .child(stop)
}

pub fn view(s: &Indicator, _: &mut Cx<Indicator>) -> El {
    let [fx, fy, fw, fh] = s.layout.frame;
    el().w_full()
        .h_full()
        .child(
            el().key("frame")
                .absolute(fx, fy)
                .size(fw.max(0.0), fh.max(0.0))
                .border(BORDER, RED),
        )
        .child(pill(s))
}

/// Layout do indicador para a seleção da sessão.
pub fn layout(target: &Target) -> Layout {
    compute(&target.monitor, target.monitor.to_logical(target.rect))
}

fn compute(m: &MonitorGeometry, sel: [f32; 4]) -> Layout {
    let screen_w = (f64::from(m.size.0) / m.scale) as f32;
    let screen_h = (f64::from(m.size.1) / m.scale) as f32;
    let [px, py, pw, ph] = place_pill(screen_w, screen_h, sel);
    let [x, y, w, h] = sel;
    // Moldura por fora da seleção; na borda do monitor ela encosta por dentro.
    let f0 = ((x - BORDER).max(0.0), (y - BORDER).max(0.0));
    let f1 = (
        (x + w + BORDER).min(screen_w),
        (y + h + BORDER).min(screen_h),
    );
    let w0 = (f0.0.min(px), f0.1.min(py));
    let w1 = (f1.0.max(px + pw), f1.1.max(py + ph));
    Layout {
        window: [w0.0, w0.1, w1.0 - w0.0, w1.1 - w0.1],
        frame: [f0.0 - w0.0, f0.1 - w0.1, f1.0 - f0.0, f1.1 - f0.1],
        pill: [px - w0.0, py - w0.1],
    }
}

/// Pílula abaixo da seleção, ou acima, ou dentro do canto superior direito
/// (ela é excluída da captura, mas evitamos cobrir a área).
fn place_pill(screen_w: f32, screen_h: f32, [x, y, w, h]: [f32; 4]) -> [f32; 4] {
    let (iw, ih) = PILL;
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
    fn pilula_fica_fora_da_selecao_quando_ha_espaco() {
        let l = compute(&M, [100.0, 100.0, 400.0, 300.0]);
        let abs = |l: &Layout| (l.window[0] + l.pill[0], l.window[1] + l.pill[1]);
        assert_eq!(abs(&l), (230.0, 408.0), "abaixo");
        let l = compute(&M, [100.0, 700.0, 400.0, 370.0]);
        assert_eq!(abs(&l).1, 700.0 - 8.0 - 40.0, "acima");
        let l = compute(&M, [0.0, 0.0, 1920.0, 1080.0]);
        assert_eq!(abs(&l).1, 8.0, "tela cheia: dentro, no topo");
    }

    #[test]
    fn moldura_contorna_a_selecao_por_fora_e_cabe_no_overlay() {
        let l = compute(&M, [100.0, 100.0, 400.0, 300.0]);
        // Overlay cobre da moldura até a pílula (abaixo).
        assert_eq!(l.window, [98.0, 98.0, 404.0, 350.0]);
        assert_eq!(l.pill, [132.0, 310.0]);
        assert_eq!(l.frame, [0.0, 0.0, 404.0, 304.0]);
        // Seleção encostada no canto: a moldura não sai do monitor.
        let l = compute(&M, [0.0, 0.0, 1920.0, 1080.0]);
        assert_eq!(l.window, [0.0, 0.0, 1920.0, 1080.0]);
        assert_eq!(l.frame, [0.0, 0.0, 1920.0, 1080.0]);
        // Escala 150%: tudo em pontos lógicos.
        let m = MonitorGeometry {
            origin: (-1600, 0),
            size: (2400, 1500),
            scale: 1.5,
        };
        let l = compute(&m, [50.0, 50.0, 200.0, 100.0]);
        // A pílula (270 pt) é mais larga que a seleção e encosta na borda esquerda.
        assert_eq!(l.frame, [48.0, 0.0, 204.0, 104.0]);
        assert_eq!(l.window[0..2], [0.0, 48.0]);
    }

    fn runtime(events: Arc<Mutex<Vec<Event>>>) -> Runtime<Indicator> {
        let mut s = Indicator::new(Arc::new(move |e| events.lock().unwrap().push(e)));
        let l = compute(&M, [100.0, 100.0, 400.0, 300.0]);
        s.start(SessionId(3), l);
        let env = Env {
            system_dark: true,
            scale: 1.0,
        };
        let mut rt = Runtime::new(s, view, (l.window[2], l.window[3]), env);
        rt.frame(0.0);
        rt
    }

    #[test]
    fn moldura_e_pilula_sao_desenhadas_nas_posicoes_do_layout() {
        let rt = runtime(Arc::new(Mutex::new(Vec::new())));
        let (fx, fy) = rt.find("frame").expect("moldura");
        assert_eq!((fx, fy), (202.0, 152.0), "centro da moldura");
        let (_, sy) = rt.find("stop").expect("botão");
        assert!(sy > 310.0, "botão na pílula abaixo da área: {sy}");
    }

    #[test]
    fn clique_dentro_da_area_nao_para_e_botao_para_uma_unica_vez() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let mut rt = runtime(events.clone());
        rt.pointer_down(200.0, 150.0);
        rt.pointer_up(200.0, 150.0);
        rt.frame(0.1);
        assert!(events.lock().unwrap().is_empty());
        let (x, y) = rt.find("stop").unwrap();
        for t in [0.2, 0.3] {
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(t);
        }
        assert_eq!(
            *events.lock().unwrap(),
            vec![Event::StopRequested { id: SessionId(3) }]
        );
    }
}
