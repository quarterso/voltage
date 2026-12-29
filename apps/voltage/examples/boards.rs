//! Reads KiCad files and says what is in them, how long it took, and for schematics how many pins meet a wire. With
//! `--picture DIR` it also paints each into a PPM file.
//! usage: boards [--picture DIR] FILE...

use std::time::Instant;

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let to = args.iter().position(|a| a == "--picture").map(|i| { args.remove(i); args.remove(i) });
    let (mut hit, mut all) = (0, 0);
    for f in args {
        let Ok(text) = std::fs::read_to_string(&f) else { println!("{f}: not text"); continue };
        let t = Instant::now();
        let name = f.rsplit('/').next().unwrap_or(&f);
        match voltage::plan::read(&text) {
            Ok(b) => {
                let read = t.elapsed().as_millis();
                let p = &b.plan;
                let t = Instant::now();
                let (w, h) = (1800usize, 1200usize);
                let ((x0, y0), (x1, y1)) = p.room;
                let look = quarter_plan::Look { at: ((x0 + x1) / 2., (y0 + y1) / 2.), scale: (w as f32 / (x1 - x0)).min(h as f32 / (y1 - y0)) * 0.95, paper: [250, 246, 238], lit: None, font: None, inks: None };
                let pic = quarter_plan::draw(p, &look, w, h);
                let drawn = t.elapsed().as_millis();
                let pins = voltage::plan::pins_on_wires(&text).unwrap_or_default();
                (hit, all) = (hit + pins.0, all + pins.1);
                println!("{name}: {} things, {} parts, {} nets, {} holes, {:?}, read {read} ms, drawn {drawn} ms{}{}", p.items.len(), p.parts.len(), p.nets.len() - 1, b.holes, b.size, if pins.1 > 0 { format!(", {} of {} pins on a wire", pins.0, pins.1) } else { String::new() }, if p.left_out.is_empty() { String::new() } else { format!(", not shown: {}", p.left_out.join(" ")) });
                if let Some(d) = &to {
                    let mut out = format!("P6 {w} {h} 255\n").into_bytes();
                    out.extend(pic.pixels.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]));
                    let _ = std::fs::write(format!("{d}/{name}.ppm"), out);
                }
            }
            Err(e) => println!("{name}: REFUSED {e}"),
        }
    }
    println!("pins on a wire: {hit} of {all}");
}
