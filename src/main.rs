use rune::{AppSpec, Cx, El, col, text};

#[derive(Default)]
struct State;

fn view(_: &State, _: &mut Cx<State>) -> El {
    col().w_full().h_full().center().child(text("Recorte GIF"))
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if let Some(code) = recorte_gif::cli::run(&args) {
        std::process::exit(code);
    }
    rune::run(AppSpec::new(
        "Recorte GIF",
        (320.0, 200.0),
        State::default,
        view,
    ));
}
