//! Lê um GIF e descreve o que ele contém, para provar o resultado de uma gravação:
//! dimensões, número de frames, duração total e a sequência de cores da paleta da fixture
//! com a duração de cada trecho. Também conta pixels "estranhos" (fora da paleta),
//! que indicariam seletor, máscara ou indicador gravados por engano.
//!
//! `cargo run --example verify_gif -- arquivo.gif [--png-dir PASTA]`

use std::fs::File;

const PALETA: [[u8; 3]; 6] = [
    [230, 30, 30],
    [30, 200, 60],
    [30, 80, 230],
    [240, 220, 20],
    [200, 40, 220],
    [20, 210, 220],
];
const NOMES: [&str; 6] = ["vermelho", "verde", "azul", "amarelo", "magenta", "ciano"];

fn nearest(px: &[u8]) -> (usize, i32) {
    PALETA
        .iter()
        .enumerate()
        .map(|(i, c)| {
            (
                i,
                (0..3)
                    .map(|k| (i32::from(px[k]) - i32::from(c[k])).abs())
                    .max()
                    .unwrap(),
            )
        })
        .min_by_key(|x| x.1)
        .unwrap()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let path = &args[0];
    let png_dir = args
        .iter()
        .position(|a| a == "--png-dir")
        .map(|i| args[i + 1].clone());
    let mut opts = gif::DecodeOptions::new();
    opts.set_color_output(gif::ColorOutput::RGBA);
    let mut d = opts
        .read_info(File::open(path).expect("abrir GIF"))
        .expect("ler GIF");
    let (w, h) = (d.width(), d.height());
    let mut canvas = vec![0u8; w as usize * h as usize * 4];
    let mut segs: Vec<(usize, u32)> = Vec::new();
    let (mut frames, mut total, mut estranhos, mut pixels) = (0u32, 0u32, 0u64, 0u64);
    while let Some(f) = d.read_next_frame().expect("frame") {
        // Composição: frames desenhados sobre o canvas (dispose Keep).
        for y in 0..f.height as usize {
            for x in 0..f.width as usize {
                let s = (y * f.width as usize + x) * 4;
                if f.buffer[s + 3] == 0 {
                    continue;
                }
                let dst = ((y + f.top as usize) * w as usize + x + f.left as usize) * 4;
                canvas[dst..dst + 4].copy_from_slice(&f.buffer[s..s + 4]);
            }
        }
        let mut votes = [0u64; 6];
        for px in canvas.as_chunks::<4>().0 {
            let (i, dist) = nearest(px);
            pixels += 1;
            if dist > 40 {
                estranhos += 1;
            } else {
                votes[i] += 1;
            }
        }
        let cor = (0..6).max_by_key(|&i| votes[i]).unwrap();
        match segs.last_mut() {
            Some((c, dur)) if *c == cor => *dur += u32::from(f.delay),
            _ => segs.push((cor, u32::from(f.delay))),
        }
        if let Some(dir) = &png_dir {
            std::fs::create_dir_all(dir).unwrap();
            let file = File::create(format!("{dir}/frame-{frames:03}.png")).unwrap();
            let mut enc = png::Encoder::new(file, u32::from(w), u32::from(h));
            enc.set_color(png::ColorType::Rgba);
            enc.write_header()
                .unwrap()
                .write_image_data(&canvas)
                .unwrap();
        }
        frames += 1;
        total += u32::from(f.delay);
    }
    let segs_json: Vec<String> = segs
        .iter()
        .map(|(c, d)| format!("{{\"cor\":\"{}\",\"cs\":{d}}}", NOMES[*c]))
        .collect();
    println!(
        "{{\"largura\":{w},\"altura\":{h},\"frames\":{frames},\"duracao_cs\":{total},\"pixels_fora_da_paleta_pct\":{:.3},\"trechos\":[{}]}}",
        estranhos as f64 * 100.0 / pixels.max(1) as f64,
        segs_json.join(",")
    );
}
