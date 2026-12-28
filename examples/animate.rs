//! Animated-demo harness: renders the scenes in [`graphrat::demos`] frame by
//! frame, either as ASCII (terminal preview) or as an animated GIF (README
//! asset).
//!
//! Usage:
//!
//! ```text
//! cargo run --example animate -- frames [scene] [count]
//! cargo run --example animate -- gif [scene|all] [outdir]
//! ```
//!
//! `scene` is one of `cube`, `accretion-disk`, `harmonograph` (default
//! `cube`); `gif` writes `<outdir>/<scene>.gif` (default outdir `demos/`,
//! default target `all`). The GIF encoder comes from the `image` dev
//! dependency, so this example never affects the shipped binary.

use std::fs::File;
use std::path::{Path, PathBuf};

use graphrat::demos::{
    self, DemoScene, BLOCK_H, BLOCK_W, DEMO_FRAMES, DEMO_FRAME_MS, DEMO_HEIGHT, DEMO_WIDTH,
};
use ratatui::{backend::TestBackend, Terminal};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mode = args.first().map(String::as_str).unwrap_or("frames");
    match mode {
        "frames" => {
            let scene = pick_scene(args.get(1).map(String::as_str));
            let count = args
                .get(2)
                .and_then(|s| s.parse().ok())
                .unwrap_or(DEMO_FRAMES);
            print_frames(scene, count);
        }
        "gif" => {
            let target = args.get(1).map(String::as_str).unwrap_or("all");
            let outdir = PathBuf::from(args.get(2).map(String::as_str).unwrap_or("demos"));
            write_gifs(target, &outdir);
        }
        other => {
            eprintln!("unknown mode `{other}` — expected `frames` or `gif`");
            eprintln!("usage: animate [frames [scene] [count] | gif [scene|all] [outdir]]");
            std::process::exit(2);
        }
    }
}

/// Resolve a scene by name; exits with the list of valid names on a miss.
fn pick_scene(name: Option<&str>) -> &'static DemoScene {
    let wanted = name.unwrap_or("cube");
    demos::SCENES
        .iter()
        .find(|s| s.name == wanted)
        .unwrap_or_else(|| {
            let names: Vec<&str> = demos::SCENES.iter().map(|s| s.name).collect();
            eprintln!(
                "unknown scene `{wanted}` — expected one of: {}",
                names.join(", ")
            );
            std::process::exit(2);
        })
}

/// Print `count` ASCII frames (terminal preview of the animation).
fn print_frames(scene: &'static DemoScene, count: usize) {
    for f in 0..count {
        let mut app = (scene.build)(f);
        println!(
            "### {} — frame {f}/{} — {}",
            scene.name, scene.frames, scene.blurb
        );
        print!("{}", render_ascii(&mut app));
        println!();
    }
}

/// Write one GIF per scene (or just `target`) into `outdir`.
fn write_gifs(target: &str, outdir: &Path) {
    std::fs::create_dir_all(outdir)
        .unwrap_or_else(|e| panic!("cannot create {}: {e}", outdir.display()));
    let scenes: Vec<&'static DemoScene> = if target == "all" {
        demos::SCENES.iter().collect()
    } else {
        vec![pick_scene(Some(target))]
    };
    for scene in scenes {
        let path = outdir.join(format!("{}.gif", scene.name));
        let mut frames = Vec::with_capacity(scene.frames);
        for f in 0..scene.frames {
            frames.push(demos::frame_to_rgb(&mut (scene.build)(f)));
        }
        encode_gif(&path, &frames)
            .unwrap_or_else(|e| panic!("cannot write {}: {e}", path.display()));
        let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        println!(
            "wrote {} — {} frames @ {}ms, {:.0} KB",
            path.display(),
            scene.frames,
            DEMO_FRAME_MS,
            size as f64 / 1024.0
        );
    }
}

/// Encode RGB frames (8×16 pixel blocks per cell) as an endlessly looping
/// GIF89a file.
fn encode_gif(path: &Path, frames: &[Vec<u8>]) -> std::io::Result<()> {
    use image::codecs::gif::{GifEncoder, Repeat};
    use image::{Delay, Frame};

    let width = u32::from(DEMO_WIDTH) * BLOCK_W;
    let height = u32::from(DEMO_HEIGHT) * BLOCK_H;
    let file = File::create(path)?;
    let mut encoder = GifEncoder::new(file);
    encoder
        .set_repeat(Repeat::Infinite)
        .map_err(|e| std::io::Error::other(e.to_string()))?;
    for rgb in frames {
        let img = rgb_to_rgba(width, height, rgb)?;
        let frame = Frame::from_parts(img, 0, 0, Delay::from_numer_denom_ms(DEMO_FRAME_MS, 1000));
        encoder
            .encode_frame(frame)
            .map_err(|e| std::io::Error::other(e.to_string()))?;
    }
    Ok(())
}

/// Expand packed RGB triples into an RGBA image of the given size.
fn rgb_to_rgba(width: u32, height: u32, rgb: &[u8]) -> std::io::Result<image::RgbaImage> {
    let mut rgba = Vec::with_capacity(rgb.len() / 3 * 4);
    for chunk in rgb.chunks(3) {
        rgba.extend_from_slice(&[chunk[0], chunk[1], chunk[2], 255]);
    }
    image::RgbaImage::from_raw(width, height, rgba)
        .ok_or_else(|| std::io::Error::other("frame size mismatch"))
}

/// Render `app` headlessly at the demo size and return it as ASCII.
fn render_ascii(app: &mut graphrat::App) -> String {
    let mut term = Terminal::new(TestBackend::new(DEMO_WIDTH, DEMO_HEIGHT)).expect("backend");
    term.draw(|f| graphrat::render(app, f)).expect("draw");
    let buf = term.backend().buffer().clone();
    let mut out = String::new();
    for y in 0..DEMO_HEIGHT {
        let row: String = (0..DEMO_WIDTH).map(|x| buf[(x, y)].symbol()).collect();
        out.push_str(row.trim_end());
        out.push('\n');
    }
    out
}
