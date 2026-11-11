//! Controlador: dono da sessão. Recebe eventos (atalho, bandeja, seletor, indicador, captura),
//! passa pela máquina de estados e executa os efeitos.
//!
//! Roda na thread da interface; tudo que bloqueia (iniciar/parar captura, finalizar o GIF)
//! vai para threads próprias, que respondem com `AppHandle::update` carregando o `SessionId`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rune::{
    Align, App, AppHandle, AppSpec, DisplayTarget, NativeDisplayId, OverlayInput, OverlayOptions,
    OverlayPlacement, OverlaySpec, ScreenEdge, Shortcut, ShortcutError, ShortcutId, Tray,
    TrayEvent, TrayIcon, TrayItem, TraySpec, WindowOptions, WindowSpec, el,
};

use crate::capture::{CaptureOptions, Recording, local_stamp, monitor_at, monitor_geometry};
use crate::session::{Effect, Event, Session, SessionId, Target};
use crate::settings::{Settings, config_path};
use crate::ui::indicator::{self, Indicator};
use crate::ui::kit;
use crate::ui::preview;
use crate::ui::result::{self, Outcome, PreviewState, ResultUi, ShellAction};
use crate::ui::selector::{self, Selector, Sink};
use crate::ui::settings_ui::{self, SettingsUi};

/// Espera após esconder o seletor antes de capturar, para o compositor removê-lo da tela.
const HIDE_GRACE: Duration = Duration::from_millis(150);

pub struct Ctl {
    session: Session,
    settings: Settings,
    recording: Option<(SessionId, Recording)>,
    unique: u64,
    me: AppHandle<Ctl>,
    selector: AppHandle<Selector>,
    indicator: IndicatorOps,
    result: AppHandle<ResultUi>,
    /// Quadros da prévia (escritos pela thread da prévia, desenhados pela janela de resultado).
    preview: rune::Pixels,
    /// Para a thread da prévia atual.
    preview_stop: Option<Arc<AtomicBool>>,
    settings_window: AppHandle<SettingsUi>,
    hotkey: Hotkey,
    /// Esc global, registrado só enquanto o indicador está na tela.
    escape: Option<ShortcutId>,
    _tray: Option<Tray>,
}

/// Registro do atalho global em runtime, compartilhado com a janela de configurações.
/// Registra o novo antes de liberar o anterior: em conflito, o anterior continua valendo.
#[derive(Clone)]
struct Hotkey {
    me: AppHandle<Ctl>,
    current: Arc<Mutex<Option<ShortcutId>>>,
}

impl Hotkey {
    fn set(&self, next: Option<&Shortcut>) -> Result<(), ShortcutError> {
        let new = next
            .map(|sc| {
                self.me
                    .register_shortcut(sc.clone(), |c: &mut Ctl, _| c.dispatch(Event::Hotkey))
            })
            .transpose()?;
        let mut current = self.current.lock().map_err(|_| ShortcutError::NotRunning)?;
        if let Some(old) = *current
            && let Err(e) = self.me.unregister_shortcut(old)
        {
            if let Some(new) = new {
                let _ = self.me.unregister_shortcut(new);
            }
            return Err(e);
        }
        *current = new;
        Ok(())
    }
}

/// Operações sobre o overlay do indicador. O Rune não reexporta `OverlayHandle`,
/// então o tipo fica capturado nestes closures.
struct IndicatorOps {
    show: Box<dyn Fn(SessionId, isize, indicator::Layout)>,
    hide: Box<dyn Fn()>,
}

/// Eventos que chegam de outras threads para o controlador.
fn sink_for(me: &AppHandle<Ctl>) -> Sink {
    let me = me.clone();
    Arc::new(move |e: Event| me.update(move |c: &mut Ctl, _| c.dispatch(e)))
}

impl Ctl {
    pub fn dispatch(&mut self, event: Event) {
        let trace = std::env::var_os("RECORTE_GIF_TRACE").is_some();
        if trace {
            eprintln!("TRACE evento {event:?} em {:?}", self.session.phase);
        }
        let effects = self.session.step(event);
        if trace {
            eprintln!("TRACE -> {:?} efeitos {effects:?}", self.session.phase);
        }
        for effect in effects {
            self.apply(effect);
        }
    }

    fn capture_ready(&mut self, id: SessionId, rec: Result<Recording, String>) {
        match rec {
            Ok(rec) => {
                self.recording = Some((id, rec));
                // Limite de duração: um evento de parada atrasado de outra sessão é ignorado.
                let me = self.me.clone();
                let max = Duration::from_secs(u64::from(self.settings.duracao_max_s));
                std::thread::spawn(move || {
                    std::thread::sleep(max);
                    me.update(move |c: &mut Ctl, _| c.dispatch(Event::StopRequested { id }));
                });
                self.dispatch(Event::CaptureStarted { id });
            }
            Err(message) => self.dispatch(Event::CaptureFailed { id, message }),
        }
    }

    fn take_recording(&mut self, id: SessionId) -> Option<Recording> {
        match self.recording.take() {
            Some((rid, rec)) if rid == id => Some(rec),
            other => {
                self.recording = other;
                None
            }
        }
    }

    fn apply(&mut self, effect: Effect) {
        match effect {
            Effect::OpenSelector { id } => self.open_selector(id),
            Effect::CloseSelector => self.selector.hide(),
            Effect::StartCapture { id, target } => self.start_capture(id, target),
            Effect::ShowIndicator { id, target } => {
                (self.indicator.show)(id, target.hmonitor, indicator::layout(&target));
                self.arm_escape(id);
            }
            Effect::HideIndicator => {
                (self.indicator.hide)();
                self.disarm_escape();
            }
            Effect::StopCapture { id } => {
                let Some(rec) = self.take_recording(id) else {
                    self.dispatch(Event::FinishFailed {
                        id,
                        message: "a gravação não estava ativa".into(),
                    });
                    return;
                };
                let me = self.me.clone();
                std::thread::spawn(move || {
                    let event = match rec.stop(local_stamp()) {
                        Ok(done) => {
                            println!(
                                "RESULTADO {} frames={} duracao_cs={}",
                                done.path.display(),
                                done.stats.frames,
                                done.stats.total_cs
                            );
                            Event::Finished {
                                id,
                                path: done.path,
                            }
                        }
                        Err(message) => Event::FinishFailed { id, message },
                    };
                    me.update(move |c: &mut Ctl, _| c.dispatch(event));
                });
            }
            Effect::CancelCapture { id } => {
                if let Some(rec) = self.take_recording(id) {
                    println!("CANCELADO sessao={}", id.0);
                    // Parar faz join da thread de captura: fora da interface.
                    std::thread::spawn(move || drop(rec));
                }
            }
            Effect::ShowResult { path } => self.show_result(Outcome::Saved(path)),
            Effect::ShowError { message } => {
                eprintln!("ERRO {message}");
                self.show_result(Outcome::Failed(message));
            }
            Effect::HideResult => {
                self.stop_preview();
                self.result.hide();
            }
        }
    }

    /// Esc descarta a gravação. O indicador não recebe foco (é um overlay não ativável),
    /// então o Esc é um atalho global que existe só durante a gravação.
    fn arm_escape(&mut self, id: SessionId) {
        self.disarm_escape();
        let shortcut: Shortcut = "escape".parse().expect("escape");
        match self.me.register_shortcut(shortcut, move |c: &mut Ctl, _| {
            c.dispatch(Event::CancelRequested { id })
        }) {
            Ok(sid) => self.escape = Some(sid),
            // Sem o Esc, Parar e o atalho continuam funcionando.
            Err(e) => eprintln!("ERRO Esc indisponível durante a gravação: {e:?}"),
        }
    }

    fn disarm_escape(&mut self) {
        if let Some(sid) = self.escape.take() {
            let _ = self.me.unregister_shortcut(sid);
        }
    }

    fn stop_preview(&mut self) {
        if let Some(stop) = self.preview_stop.take() {
            stop.store(true, Ordering::Relaxed);
        }
    }

    /// Decodifica e toca a prévia fora da interface; a janela recebe os fatos do arquivo.
    fn start_preview(&mut self, path: std::path::PathBuf) {
        self.stop_preview();
        let stop = Arc::new(AtomicBool::new(false));
        self.preview_stop = Some(stop.clone());
        let pixels = self.preview.clone();
        let window = self.result.clone();
        std::thread::spawn(move || {
            let first = pixels.clone();
            let decoded = preview::decode(
                &path,
                preview::MAX_PX,
                preview::BUDGET,
                &stop,
                |w, h, px| first.set(w, h, px.to_vec()),
            );
            if stop.load(Ordering::Relaxed) {
                return;
            }
            match decoded {
                Ok(p) => {
                    let info = p.info;
                    window.update(move |s: &mut ResultUi, _| {
                        s.preview_state = PreviewState::Ready(info)
                    });
                    preview::play(p, pixels, stop);
                }
                Err(e) => {
                    eprintln!("ERRO prévia: {e}");
                    window
                        .update(|s: &mut ResultUi, _| s.preview_state = PreviewState::Unavailable);
                }
            }
        });
    }

    fn show_result(&mut self, outcome: Outcome) {
        let size = outcome.size();
        match &outcome {
            Outcome::Saved(path) => self.start_preview(path.clone()),
            Outcome::Failed(_) => self.stop_preview(),
        }
        self.result
            .update(move |s: &mut ResultUi, tx: &mut rune::Tx| {
                s.set(outcome);
                tx.resize_window_instant(size);
            });
        self.result.place(
            DisplayTarget::UnderPointer,
            OverlayPlacement::Edge {
                edge: ScreenEdge::Bottom,
                margin: 80.0,
                align: Align::End,
                inset: 24.0,
            },
        );
        self.result.open();
    }

    fn open_selector(&mut self, id: SessionId) {
        let (x, y) = crate::platform::cursor_pos();
        let found = monitor_at(x, y).and_then(|h| monitor_geometry(h).map(|g| (h, g)));
        let Some((hmonitor, monitor)) = found else {
            self.dispatch(Event::SelectionCancelled { id });
            return;
        };
        let max = (self.settings.largura_max, self.settings.altura_max);
        self.selector
            .update(move |s: &mut Selector, _| s.reset(id, hmonitor, monitor, max));
        self.selector.place(
            DisplayTarget::Native(NativeDisplayId::Windows(hmonitor)),
            OverlayPlacement::FullScreen,
        );
        self.selector.open();
    }

    fn start_capture(&mut self, id: SessionId, target: Target) {
        self.unique += 1;
        let unique = self.unique;
        let opts = CaptureOptions {
            fps: self.settings.fps,
            cursor: self.settings.cursor,
        };
        let dir = self.settings.pasta.clone();
        let me = self.me.clone();
        let failed = self.me.clone();
        std::thread::spawn(move || {
            std::thread::sleep(HIDE_GRACE);
            let notify: crate::capture::Notify = Arc::new(move |message: String| {
                failed
                    .update(move |c: &mut Ctl, _| c.dispatch(Event::CaptureFailed { id, message }))
            });
            let rec = Recording::start(target, opts, &dir, unique, notify);
            me.update(move |c: &mut Ctl, _| c.capture_ready(id, rec));
        });
    }

    fn register_initial_shortcut(&mut self) {
        let atalho = self.settings.atalho.clone();
        let result = atalho
            .parse::<Shortcut>()
            .map_err(|e| format!("{e:?}"))
            .and_then(|sc| self.hotkey.set(Some(&sc)).map_err(|e| format!("{e:?}")));
        match result {
            Ok(()) => println!("PRONTO atalho={atalho}"),
            Err(e) => {
                let message = format!(
                    "o atalho {atalho} não pôde ser registrado ({e}). Escolha outro em Configurações (ícone na bandeja)."
                );
                eprintln!("ERRO {message}");
                self.settings_window
                    .update(|s: &mut SettingsUi, _| s.recorder.mark_unregistered());
                self.show_result(Outcome::Failed(message));
            }
        }
    }

    fn apply_settings(&mut self, settings: Settings) {
        if let Err(e) = settings.save(&config_path()) {
            eprintln!("ERRO {e}");
        }
        self.settings = settings;
    }
}

fn tray_icon() -> TrayIcon {
    let n = 32u32;
    let mut px = vec![0u8; (n * n * 4) as usize];
    for y in 0..n {
        for x in 0..n {
            let (dx, dy) = (x as f32 - 15.5, y as f32 - 15.5);
            let d = (dx * dx + dy * dy).sqrt();
            let i = ((y * n + x) * 4) as usize;
            if d < 14.0 {
                px[i..i + 4].copy_from_slice(&[235, 50, 50, 255]);
            }
            if d < 6.0 {
                px[i..i + 4].copy_from_slice(&[255, 255, 255, 255]);
            }
        }
    }
    TrayIcon::rgba(n, n, px)
}

fn run_shell(action: ShellAction) {
    match action {
        ShellAction::Open(p) => crate::platform::open_path(&p),
        ShellAction::Reveal(p) => crate::platform::reveal_path(&p),
    }
}

/// Inicia o aplicativo residente (bandeja + atalho).
pub fn run() {
    crate::platform::enable_dpi_awareness();
    if !rune::single_instance("recorte-gif") {
        return;
    }
    let (settings, settings_error) = Settings::load_or_create(&config_path());
    let removed = crate::output::clean_orphans(&settings.pasta);
    if removed > 0 {
        eprintln!("removidos {removed} temporários de execuções anteriores");
    }

    let mut app = App::new(AppSpec::new(
        "Recorte GIF",
        (1.0, 1.0),
        || unreachable!("o estado vem de App::init"),
        |_: &Ctl, _| el(),
    ))
    .windowless()
    // Necessário para o Esc sem modificadores durante a gravação.
    .allow_unmodified_shortcuts();
    let me = app.handle();
    let hotkey = Hotkey {
        me: me.clone(),
        current: Arc::new(Mutex::new(None)),
    };
    let sink = sink_for(&me);

    let (selector, _) = app.window(
        WindowSpec::new(
            "selector",
            AppSpec {
                on_key: Some(selector::on_key),
                min_size: Some((1.0, 1.0)),
                ..AppSpec::new(
                    "Recorte GIF — seleção",
                    (800.0, 600.0),
                    || unreachable!(),
                    selector::view,
                )
            },
        )
        .state(Selector::new(sink.clone()))
        .options(WindowOptions {
            transparent: true,
            borderless: true,
            always_on_top: true,
            visible: false,
            resizable: false,
            min_size: Some((1.0, 1.0)),
            ..Default::default()
        }),
    );

    let indicator = app.overlay(
        OverlaySpec {
            name: "Recorte GIF — gravando",
            size: indicator::PILL,
            edge: ScreenEdge::Top,
            margin: 0.0,
            align: Align::Start,
            inset: 0.0,
            interactive: true,
            view: indicator::view,
        }
        .options(OverlayOptions {
            exclude_from_capture: true,
            input: OverlayInput::Regions,
            ..Default::default()
        })
        .poll(indicator::poll)
        .on_created(|c| {
            println!(
                "INDICADOR exclusao_captura={:?}",
                c.capabilities.capture_exclusion
            )
        }),
        Indicator::new(sink.clone()),
    );
    let (ind_show, ind_hide) = (indicator.clone(), indicator);
    let indicator = IndicatorOps {
        show: Box::new(move |id, hmonitor, layout: indicator::Layout| {
            let [x, y, width, height] = layout.window;
            ind_show.update(move |s: &mut Indicator, _| s.start(id, layout));
            ind_show.set_display(DisplayTarget::Native(NativeDisplayId::Windows(hmonitor)));
            ind_show.set_placement(Some(OverlayPlacement::Rect {
                x,
                y,
                width,
                height,
            }));
            ind_show.show();
        }),
        hide: Box::new(move || {
            ind_hide.update(|s: &mut Indicator, _| s.id = None);
            ind_hide.hide();
        }),
    };

    let result_state = ResultUi::new(sink.clone(), Arc::new(run_shell));
    let preview_pixels = result_state.preview.clone();
    let (result, _) = app.window(
        WindowSpec::new(
            "result",
            AppSpec {
                min_size: Some(result::SIZE_FAILED),
                fonts: kit::FONTS,
                families: kit::FAMILIES,
                ..AppSpec::new("Recorte GIF", result::SIZE, || unreachable!(), result::view)
            },
        )
        .state(result_state)
        .options(WindowOptions {
            visible: false,
            resizable: false,
            always_on_top: true,
            min_size: Some(result::SIZE_FAILED),
            max_size: Some(result::SIZE),
            ..Default::default()
        }),
    );

    let save_handle = me.clone();
    let register = hotkey.clone();
    let mut settings_state = SettingsUi::new(
        settings.clone(),
        std::rc::Rc::new(move |next: Option<&Shortcut>| register.set(next)),
        Arc::new(move |s: Settings| save_handle.update(move |c: &mut Ctl, _| c.apply_settings(s))),
    );
    settings_state.open_folder = Arc::new(crate::platform::open_path);
    let (settings_window, _) = app.window(
        WindowSpec::new(
            "settings",
            AppSpec {
                min_size: Some(settings_ui::SIZE),
                fonts: kit::FONTS,
                families: kit::FAMILIES,
                ..AppSpec::new(
                    "Recorte GIF — Configurações",
                    settings_ui::SIZE,
                    || unreachable!(),
                    settings_ui::view,
                )
            },
        )
        .state(settings_state)
        .options(WindowOptions {
            visible: false,
            resizable: false,
            min_size: Some(settings_ui::SIZE),
            max_size: Some(settings_ui::SIZE),
            ..Default::default()
        }),
    );
    let tray_settings = settings_window.clone();

    let tray_handle = me.clone();
    let folder = settings.pasta.clone();
    let tray = Tray::new(
        TraySpec::new("recorte-gif", "Recorte GIF", tray_icon())
            .tooltip(format!("Recorte GIF — {}", settings.atalho))
            .menu(vec![
                TrayItem::action("gravar", format!("Gravar região ({})", settings.atalho)),
                TrayItem::action("pasta", "Abrir pasta dos GIFs"),
                TrayItem::action("config", "Configurações…"),
                TrayItem::Separator,
                TrayItem::action("sair", "Sair"),
            ]),
        move |event| match event {
            TrayEvent::Activate { .. } => {
                tray_handle.update(|c: &mut Ctl, _| c.dispatch(Event::Hotkey))
            }
            TrayEvent::Menu(id) if id == "gravar" => {
                tray_handle.update(|c: &mut Ctl, _| c.dispatch(Event::Hotkey))
            }
            TrayEvent::Menu(id) if id == "pasta" => {
                let _ = std::fs::create_dir_all(&folder);
                crate::platform::open_path(&folder);
            }
            TrayEvent::Menu(id) if id == "config" => tray_settings.open(),
            TrayEvent::Menu(id) if id == "sair" => tray_handle.quit(),
            _ => {}
        },
    )
    .map_err(|e| eprintln!("bandeja indisponível: {e:?}"))
    .ok();

    let me2 = me.clone();
    let app = app.init(move || Ctl {
        session: Session::default(),
        settings,
        recording: None,
        unique: 0,
        me: me2,
        selector,
        indicator,
        result,
        preview: preview_pixels,
        preview_stop: None,
        settings_window,
        hotkey,
        escape: None,
        _tray: tray,
    });

    let open_settings = std::env::args().any(|a| a == "--configuracoes");
    // Depois que o host existe: registra o atalho e reporta erros de configuração.
    let checker = me.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(800));
        checker.update(move |c: &mut Ctl, _| {
            if let Some(e) = settings_error {
                c.show_result(Outcome::Failed(e));
            }
            c.register_initial_shortcut();
            if open_settings {
                c.settings_window.open();
            }
        });
    });
    app.run();
}
