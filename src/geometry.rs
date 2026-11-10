//! Espaços de coordenadas da seleção.
//!
//! - [`LogicalPoint`]: pontos lógicos da interface, locais à janela do seletor.
//! - [`DesktopRect`]: pixels físicos globais do desktop (origens podem ser negativas).
//! - [`MonitorRect`]: pixels físicos locais ao monitor capturado (origem 0,0).

/// Ponto em pontos lógicos, relativo ao canto superior esquerdo da janela do seletor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LogicalPoint {
    pub x: f32,
    pub y: f32,
}

/// Retângulo em pixels físicos globais do desktop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DesktopRect {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

/// Retângulo em pixels físicos locais ao monitor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MonitorRect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl MonitorRect {
    pub fn right(&self) -> u32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> u32 {
        self.y + self.h
    }
}

/// Monitor em que a seleção acontece: origem física global, tamanho físico e escala.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MonitorGeometry {
    pub origin: (i32, i32),
    pub size: (u32, u32),
    pub scale: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectionError {
    /// Área vazia (ou menor que o mínimo) depois de normalizar e limitar ao monitor.
    Empty,
    /// Área maior que o limite configurado.
    TooLarge { w: u32, h: u32, max: (u32, u32) },
}

impl std::fmt::Display for SelectionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Empty => write!(f, "a seleção está vazia"),
            Self::TooLarge { w, h, max } => {
                write!(f, "a seleção {w}×{h} excede o limite {}×{}", max.0, max.1)
            }
        }
    }
}

/// Menor lado aceito, em pixels físicos.
pub const MIN_SIDE: u32 = 8;

impl MonitorGeometry {
    /// Converte um arraste em pontos lógicos locais à janela que cobre o monitor
    /// para um retângulo em pixels físicos locais ao monitor.
    ///
    /// Normaliza qualquer direção de arraste, limita aos bounds do monitor e rejeita áreas vazias.
    /// A escala só é aplicada aos deslocamentos locais, nunca à origem global do monitor.
    pub fn selection(
        &self,
        a: LogicalPoint,
        b: LogicalPoint,
        max: (u32, u32),
    ) -> Result<MonitorRect, SelectionError> {
        let s = self.scale.max(0.01);
        let to_px = |v: f32| f64::from(v) * s;
        let (x0, x1) = (to_px(a.x.min(b.x)), to_px(a.x.max(b.x)));
        let (y0, y1) = (to_px(a.y.min(b.y)), to_px(a.y.max(b.y)));
        let clamp = |v: f64, hi: u32| v.round().clamp(0.0, f64::from(hi)) as u32;
        let (x0, x1) = (clamp(x0, self.size.0), clamp(x1, self.size.0));
        let (y0, y1) = (clamp(y0, self.size.1), clamp(y1, self.size.1));
        let (w, h) = (x1 - x0, y1 - y0);
        if w < MIN_SIDE || h < MIN_SIDE {
            return Err(SelectionError::Empty);
        }
        if w > max.0 || h > max.1 {
            return Err(SelectionError::TooLarge { w, h, max });
        }
        Ok(MonitorRect { x: x0, y: y0, w, h })
    }

    /// Converte um retângulo local ao monitor para pixels físicos globais do desktop.
    pub fn to_desktop(&self, r: MonitorRect) -> DesktopRect {
        DesktopRect {
            x: self.origin.0 + r.x as i32,
            y: self.origin.1 + r.y as i32,
            w: r.w,
            h: r.h,
        }
    }

    /// Converte um retângulo local ao monitor para pontos lógicos locais à janela que o cobre.
    pub fn to_logical(&self, r: MonitorRect) -> [f32; 4] {
        let s = self.scale.max(0.01);
        let f = |v: u32| (f64::from(v) / s) as f32;
        [f(r.x), f(r.y), f(r.w), f(r.h)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAX: (u32, u32) = (1920, 1200);

    fn p(x: f32, y: f32) -> LogicalPoint {
        LogicalPoint { x, y }
    }

    fn mon(origin: (i32, i32), size: (u32, u32), scale: f64) -> MonitorGeometry {
        MonitorGeometry {
            origin,
            size,
            scale,
        }
    }

    #[test]
    fn arraste_em_qualquer_direcao_gera_o_mesmo_retangulo() {
        let m = mon((0, 0), (1920, 1080), 1.0);
        let want = MonitorRect {
            x: 100,
            y: 50,
            w: 200,
            h: 150,
        };
        for (a, b) in [
            (p(100.0, 50.0), p(300.0, 200.0)),
            (p(300.0, 200.0), p(100.0, 50.0)),
            (p(300.0, 50.0), p(100.0, 200.0)),
            (p(100.0, 200.0), p(300.0, 50.0)),
        ] {
            assert_eq!(m.selection(a, b, MAX), Ok(want));
        }
    }

    #[test]
    fn escala_fracionaria_multiplica_somente_o_deslocamento_local() {
        // Monitor secundário à esquerda e acima, 150%.
        let m = mon((-2880, -200), (2880, 1620), 1.5);
        let r = m.selection(p(10.0, 20.0), p(110.0, 70.0), MAX).unwrap();
        assert_eq!(
            r,
            MonitorRect {
                x: 15,
                y: 30,
                w: 150,
                h: 75
            }
        );
        assert_eq!(
            m.to_desktop(r),
            DesktopRect {
                x: -2865,
                y: -170,
                w: 150,
                h: 75
            }
        );
        let l = m.to_logical(r);
        assert_eq!(l, [10.0, 20.0, 100.0, 50.0]);
    }

    #[test]
    fn escalas_comuns_arredondam_para_pixels_inteiros() {
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let m = mon((0, 0), (3840, 2160), scale);
            let r = m
                .selection(p(33.3, 17.7), p(233.3, 117.7), (4000, 4000))
                .unwrap();
            let expect_w = ((233.3f64 * scale).round() - (33.3f64 * scale).round()) as u32;
            assert_eq!(r.w, expect_w, "escala {scale}");
            assert!(r.right() <= 3840 && r.bottom() <= 2160);
        }
    }

    #[test]
    fn selecao_e_limitada_aos_bounds_do_monitor() {
        let m = mon((1920, 0), (1280, 720), 1.0);
        let r = m
            .selection(p(-50.0, -50.0), p(5000.0, 5000.0), MAX)
            .unwrap();
        assert_eq!(
            r,
            MonitorRect {
                x: 0,
                y: 0,
                w: 1280,
                h: 720
            }
        );
        assert_eq!(m.to_desktop(r).x, 1920);
    }

    #[test]
    fn area_vazia_ou_minuscula_e_rejeitada() {
        let m = mon((0, 0), (1920, 1080), 1.0);
        assert_eq!(
            m.selection(p(10.0, 10.0), p(10.0, 10.0), MAX),
            Err(SelectionError::Empty)
        );
        assert_eq!(
            m.selection(p(10.0, 10.0), p(500.0, 12.0), MAX),
            Err(SelectionError::Empty)
        );
        // Totalmente fora do monitor.
        assert_eq!(
            m.selection(p(-100.0, -100.0), p(-10.0, -10.0), MAX),
            Err(SelectionError::Empty)
        );
    }

    #[test]
    fn area_acima_do_limite_e_rejeitada() {
        let m = mon((0, 0), (3840, 2160), 1.0);
        assert!(matches!(
            m.selection(p(0.0, 0.0), p(3000.0, 100.0), MAX),
            Err(SelectionError::TooLarge { w: 3000, .. })
        ));
    }
}
