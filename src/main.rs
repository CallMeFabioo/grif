use rune::{AppSpec, Cx, El, col, text};

#[derive(Default)]
struct State;

fn view(_: &State, _: &mut Cx<State>) -> El {
    col().w_full().h_full().center().child(text("Recorte GIF"))
}

fn main() {
    rune::run(AppSpec::new("Recorte GIF", (320.0, 200.0), State::default, view));
}
