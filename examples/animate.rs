//! Unified demonstration export and QA pipeline for Graphrat.
//!
//! Renders every official demo in [`graphrat::demos::ALL_DEMOS`] — the two
//! flagship exports (Mandelbrot deep zoom, two-source interference) plus the
//! classic terminal scenes — as GIFs, MP4s, PNG stills, contact sheets, and
//! a plot-region motion QA report.
//!
//! Usage:
//!
//! ```text
//! cargo run --release --example animate -- frames [scene] [count]   # ASCII preview (classic scenes)
//! cargo run --release --example animate -- gif [demo|all] [outdir]  # looping GIFs (default outdir: demos)
//! cargo run --release --example animate -- mp4 [demo|all] [outdir]  # MP4s via ffmpeg (optional)
//! cargo run --release --example animate -- png <demo> <frame> <path># single representative frame
//! cargo run --release --example animate -- sheet <demo> [path]      # 6-frame contact sheet
//! cargo run --example animate -- qa [demo|all]                      # motion QA (plot-region)
//! cargo run --release --example animate -- interference             # shorthand for `gif interference demos`
//! ```
//!
//! The GIF/PNG encoders come from the `image` dev dependency, so this
//! example never affects the shipped binary. MP4 export shells out to
//! `ffmpeg` when it is on PATH and reports a clear error when it is not.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::Command;

use graphrat::demos::{
    self, Demo, DemoScene, BLOCK_H, BLOCK_W, DEMO_FRAMES, DEMO_HEIGHT, DEMO_WIDTH, PLOT_H, PLOT_W,
    PLOT_X, PLOT_Y,
};
use ratatui::{backend::TestBackend, Terminal};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mode = args.first().map(String::as_str).unwrap_or("frames");
    // Shorthand: a bare demo name (`animate -- mandelbrot`) exports its GIF.
    if is_demo_name(mode) {
        write_gifs(mode, &PathBuf::from("demos"), 1, 1, "");
        return;
    }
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
            // `gif [demo|all] [outdir] [--scale N] [--every M] [--suffix S]`
            // --scale N halves resolution (N=2 → half width/height, must
            // divide exactly); --every M keeps every M-th frame and scales
            // the delay by M (same wall-clock loop, fewer frames); --suffix
            // names the file `<demo><suffix>.gif` so previews don't clobber
            // full exports.
            let mut target = "all";
            let mut outdir = PathBuf::from("demos");
            let mut scale = 1u32;
            let mut every = 1u32;
            let mut suffix = String::new();
            let mut positional: Vec<&str> = Vec::new();
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--scale" => {
                        scale = args
                            .get(i + 1)
                            .and_then(|s| s.parse().ok())
                            .unwrap_or_else(|| panic!("--scale needs a number"));
                        i += 2;
                    }
                    "--every" => {
                        every = args
                            .get(i + 1)
                            .and_then(|s| s.parse().ok())
                            .unwrap_or_else(|| panic!("--every needs a number"));
                        i += 2;
                    }
                    "--suffix" => {
                        suffix = args
                            .get(i + 1)
                            .cloned()
                            .unwrap_or_else(|| panic!("--suffix needs a value"));
                        i += 2;
                    }
                    flag if flag.starts_with("--") => panic!("unknown flag {flag}"),
                    _ => {
                        positional.push(args[i].as_str());
                        i += 1;
                    }
                }
            }
            if let Some(t) = positional.first() {
                target = t;
            }
            if let Some(o) = positional.get(1) {
                outdir = PathBuf::from(o);
            }
            write_gifs(target, &outdir, scale, every, &suffix);
        }
        "mp4" => {
            let target = args.get(1).map(String::as_str).unwrap_or("all");
            let outdir = PathBuf::from(args.get(2).map(String::as_str).unwrap_or("demos"));
            write_mp4s(target, &outdir);
        }
        "png" => {
            let demo = pick_demo(args.get(1).map(String::as_str));
            let frame = args
                .get(2)
                .and_then(|s| s.parse().ok())
                .unwrap_or(0)
                .min(demo.frames() - 1);
            let path = PathBuf::from(args.get(3).map(String::as_str).unwrap_or(&format!(
                "{}_frame{:04}.png",
                demo.name(),
                frame
            )));
            let (w, h) = demo.frame_size();
            write_png(&path, &demo.render_frame(frame), w, h);
            println!("wrote {} ({}×{})", path.display(), w, h);
        }
        "sheet" => {
            let demo = pick_demo(args.get(1).map(String::as_str));
            let path = PathBuf::from(
                args.get(2)
                    .map(String::as_str)
                    .unwrap_or(&format!("{}_sheet.png", demo.name())),
            );
            write_contact_sheet(&path, demo);
        }
        "qa" => {
            let target = args.get(1).map(String::as_str).unwrap_or("all");
            run_qa(target);
        }
        other => {
            eprintln!("unknown mode `{other}`");
            eprintln!(
                "usage: animate [frames [scene] [count] | gif [demo|all] [outdir] \
                 [--scale N] [--every M] [--suffix S] | \
                 mp4 [demo|all] [outdir] | png <demo> <frame> <path> | \
                 sheet <demo> [path] | qa [demo|all] | <demo>]"
            );
            std::process::exit(2);
        }
    }
}

fn is_demo_name(name: &str) -> bool {
    !matches!(
        name,
        "frames" | "gif" | "mp4" | "png" | "sheet" | "qa" | "all" | "help" | "-h" | "--help"
    ) && pick_demo_opt(name).is_some()
}

/// Resolve one official demo by name.
fn pick_demo(name: Option<&str>) -> &'static Demo {
    pick_demo_opt(name.unwrap_or("mandelbrot"))
        .unwrap_or_else(|| missing_demo(name.unwrap_or("mandelbrot")))
}

fn pick_demo_opt(name: &str) -> Option<&'static Demo> {
    demos::ALL_DEMOS.iter().find(|d| d.name() == name)
}

fn missing_demo(name: &str) -> ! {
    let names: Vec<&str> = demos::ALL_DEMOS.iter().map(|d| d.name()).collect();
    eprintln!(
        "unknown demo `{name}` — expected one of: {}",
        names.join(", ")
    );
    std::process::exit(2);
}

fn demos_for(target: &str) -> Vec<&'static Demo> {
    if target == "all" {
        demos::ALL_DEMOS.iter().collect()
    } else {
        vec![pick_demo(Some(target))]
    }
}

/// Resolve a classic terminal scene by name (ASCII `frames` mode only).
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

/// Print `count` ASCII frames (terminal preview of a classic scene).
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

// ---------------------------------------------------------------------------
// GIF export
// ---------------------------------------------------------------------------

/// Write one GIF per demo (or just `target`) into `outdir`, then decode it
/// back to verify frame count, dimensions and timing.
fn write_gifs(target: &str, outdir: &Path, scale: u32, every: u32, suffix: &str) {
    std::fs::create_dir_all(outdir)
        .unwrap_or_else(|e| panic!("cannot create {}: {e}", outdir.display()));
    let scale = scale.max(1);
    let every = every.max(1);
    for demo in demos_for(target) {
        let path = outdir.join(format!("{}{suffix}.gif", demo.name()));
        let (w, h) = demo.frame_size();
        assert!(
            w % scale == 0 && h % scale == 0,
            "--scale {scale} does not divide {}×{}",
            w,
            h
        );
        let idx: Vec<usize> = (0..demo.frames()).step_by(every as usize).collect();
        let t0 = std::time::Instant::now();
        let mut frames = Vec::with_capacity(idx.len());
        for &f in &idx {
            frames.push(demo.render_frame(f));
        }
        encode_gif(&path, &frames, demo, scale, every)
            .unwrap_or_else(|e| panic!("cannot write {}: {e}", path.display()));
        let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        verify_gif(
            &path,
            idx.len(),
            w / scale,
            h / scale,
            demo.frame_ms() * every,
        );
        println!(
            "wrote {} — {} frames @ {}ms ({}×{}), {:.0} KB, rendered in {:.1}s",
            path.display(),
            idx.len(),
            demo.frame_ms() * every,
            w / scale,
            h / scale,
            size as f64 / 1024.0,
            t0.elapsed().as_secs_f64()
        );
    }
}

/// Encode RGB frames (packed 3 bytes/pixel) as an endlessly looping GIF89a.
fn encode_gif(
    path: &Path,
    frames: &[Vec<u8>],
    demo: &Demo,
    scale: u32,
    every: u32,
) -> std::io::Result<()> {
    use image::codecs::gif::{GifEncoder, Repeat};
    use image::{Delay, Frame};

    let (width, height) = demo.frame_size();
    let (sw, sh) = (width / scale, height / scale);
    let file = File::create(path)?;
    let mut encoder = GifEncoder::new(file);
    encoder
        .set_repeat(Repeat::Infinite)
        .map_err(|e| std::io::Error::other(e.to_string()))?;
    let delay_ms = demo.frame_ms() * every;
    for rgb in frames {
        let img = rgb_to_rgba(width, height, rgb)?;
        let img = if scale > 1 {
            image::DynamicImage::ImageRgba8(img)
                .resize(sw, sh, image::imageops::FilterType::Lanczos3)
                .to_rgba8()
        } else {
            img
        };
        // `from_numer_denom_ms(a, b)` is a fraction *in milliseconds*
        // (a/b ms), so a whole-ms delay is `(ms, 1)` — passing `(ms, 1000)`
        // encoded a sub-millisecond delay that truncated to 0 cs, making
        // every GIF play at maximum speed.
        let frame = Frame::from_parts(img, 0, 0, Delay::from_numer_denom_ms(delay_ms, 1));
        encoder
            .encode_frame(frame)
            .map_err(|e| std::io::Error::other(e.to_string()))?;
    }
    Ok(())
}

/// Decode a GIF back and verify frame count, size and delay — the encoder
/// must not silently drop or duplicate frames.
fn verify_gif(path: &Path, expect_frames: usize, w: u32, h: u32, expect_ms: u32) {
    use image::codecs::gif::GifDecoder;
    use image::AnimationDecoder;
    use std::io::BufReader;

    // `into_frames` needs BufRead + Seek; File is Seek but not BufRead.
    let file = BufReader::new(File::open(path).expect("gif exists"));
    let decoder = GifDecoder::new(file).expect("gif decodes");
    let mut count = 0;
    let mut delay_ms = None;
    for decoded in decoder.into_frames() {
        let frame = decoded
            .unwrap_or_else(|e| panic!("{}: decode failed at frame {count}: {e}", path.display()));
        count += 1;
        if count == 1 {
            let (fw, fh) = frame.buffer().dimensions();
            assert_eq!(
                (fw, fh),
                (w, h),
                "{}: frame dimensions drifted",
                path.display()
            );
            delay_ms = Some(frame.delay().numer_denom_ms());
        }
    }
    assert_eq!(
        count,
        expect_frames,
        "{}: encoded {count} frames, expected {expect_frames}",
        path.display()
    );
    let (num, den) = delay_ms.expect("first frame delay");
    // `numer_denom_ms` reports the delay as a fraction OF MILLISECONDS
    // (numer/denom ms), not of seconds — reading it as num*1000/den
    // misreports a correct 40 ms delay as 40000 ms.
    let ms = num as f64 / den as f64;
    assert!(
        (ms - expect_ms as f64).abs() < 11.0,
        "{}: frame delay {ms}ms, expected ~{expect_ms}ms",
        path.display()
    );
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

// ---------------------------------------------------------------------------
// MP4 export (optional ffmpeg integration)
// ---------------------------------------------------------------------------

/// Render each demo to PNG frames in a staging directory and mux them with
/// ffmpeg. Skipped with a clear message when ffmpeg is not on PATH.
fn write_mp4s(target: &str, outdir: &Path) {
    if Command::new("ffmpeg").arg("-version").output().is_err() {
        eprintln!("ffmpeg not found on PATH — MP4 export skipped (GIF export still works)");
        return;
    }
    std::fs::create_dir_all(outdir)
        .unwrap_or_else(|e| panic!("cannot create {}: {e}", outdir.display()));
    for demo in demos_for(target) {
        let stage = outdir.join(format!(".frames_{}", demo.name()));
        std::fs::create_dir_all(&stage)
            .unwrap_or_else(|e| panic!("cannot create {}: {e}", stage.display()));
        let t0 = std::time::Instant::now();
        let (fw, fh) = demo.frame_size();
        for f in 0..demo.frames() {
            let path = stage.join(format!("frame_{:05}.png", f));
            write_png(&path, &demo.render_frame(f), fw, fh);
        }
        let out = outdir.join(format!("{}.mp4", demo.name()));
        // 25 fps default; framerate derived from the demo's frame delay.
        let fps = format!("{:.6}", 1000.0 / demo.frame_ms() as f64);
        let status = Command::new("ffmpeg")
            .args([
                "-y",
                "-loglevel",
                "error",
                "-framerate",
                &fps,
                "-i",
                &format!("{}/frame_%05d.png", stage.display()),
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
                "-crf",
                "18",
                "-movflags",
                "+faststart",
            ])
            .arg(&out)
            .status()
            .expect("ffmpeg spawns");
        assert!(status.success(), "ffmpeg failed for {}", demo.name());
        // Clean up the staging frames.
        let _ = std::fs::remove_dir_all(&stage);
        let size = std::fs::metadata(&out).map(|m| m.len()).unwrap_or(0);
        println!(
            "wrote {} — {} frames @ {fps} fps, {:.0} KB, rendered in {:.1}s",
            out.display(),
            demo.frames(),
            size as f64 / 1024.0,
            t0.elapsed().as_secs_f64()
        );
    }
}

// ---------------------------------------------------------------------------
// PNG stills and contact sheets
// ---------------------------------------------------------------------------

fn write_png(path: &Path, rgb: &[u8], w: u32, h: u32) {
    let rgba: Vec<u8> = rgb
        .chunks(3)
        .flat_map(|c| [c[0], c[1], c[2], 255])
        .collect();
    assert_eq!(
        rgba.len() / 4,
        (w as usize) * (h as usize),
        "{}: frame buffer does not match {}×{}",
        path.display(),
        w,
        h
    );
    image::save_buffer(path, &rgba, w, h, image::ColorType::Rgba8)
        .unwrap_or_else(|e| panic!("cannot write {}: {e}", path.display()));
}

/// Six evenly spaced frames tiled 3×2 into one contact-sheet PNG.
fn write_contact_sheet(path: &Path, demo: &Demo) {
    let (fw, fh) = demo.frame_size();
    let (tw, th) = (fw / 3, fh / 3); // 3× downscale keeps the sheet readable
    let gap = 8u32;
    let cols = 3u32;
    let rows = 2u32;
    let sheet_w = cols * tw + (cols + 1) * gap;
    let sheet_h = rows * th + (rows + 1) * gap;
    let mut sheet = vec![17u8; (sheet_w * sheet_h * 3) as usize];
    for k in 0..6 {
        let i = (k * demo.frames()) / 6;
        let frame = demo.render_frame(i);
        let small = graphrat::fractal::upscale(&frame, fw, fh, tw, th);
        let ox = gap + (k as u32 % cols) * (tw + gap);
        let oy = gap + (k as u32 / cols) * (th + gap);
        for y in 0..th {
            let dst = (((oy + y) * sheet_w + ox) * 3) as usize;
            let src_off = (y * tw * 3) as usize;
            let row = (tw * 3) as usize;
            sheet[dst..dst + row].copy_from_slice(&small[src_off..src_off + row]);
        }
    }
    let rgba: Vec<u8> = sheet
        .chunks(3)
        .flat_map(|c| [c[0], c[1], c[2], 255])
        .collect();
    image::save_buffer(path, &rgba, sheet_w, sheet_h, image::ColorType::Rgba8)
        .unwrap_or_else(|e| panic!("cannot write {}: {e}", path.display()));
    println!(
        "wrote {} — 6 frames of {} tiled 3×2 at {}×{} each",
        path.display(),
        demo.name(),
        tw,
        th
    );
}

// ---------------------------------------------------------------------------
// Motion QA (plot-region)
// ---------------------------------------------------------------------------

/// Plot-region motion QA: renders every frame, hashes the plot region, and
/// measures consecutive-frame change *inside the plot only* — sidebar text
/// or a counter ticking must not make a static graph pass. Also verifies the
/// loop closes (last→first change ≈ typical consecutive change).
fn run_qa(target: &str) {
    let mut all_ok = true;
    for demo in demos_for(target) {
        let ok = qa_demo(demo);
        if !ok {
            all_ok = false;
        }
    }
    if !all_ok {
        std::process::exit(1);
    }
}

fn qa_demo(demo: &Demo) -> bool {
    let (fw, fh) = demo.frame_size();
    // Plot region in pixels, per demo kind.
    let (px0, py0, pw, ph) = match demo {
        Demo::Flagship(_) => (PLOT_X, PLOT_Y, PLOT_W, PLOT_H),
        Demo::App(scene) => {
            // `layout()` reflects the last rendered area, so render once to
            // populate `last_area` before reading the plot geometry.
            let mut app = (scene.build)(0);
            let mut term =
                Terminal::new(TestBackend::new(DEMO_WIDTH, DEMO_HEIGHT)).expect("backend");
            term.draw(|f| graphrat::render(&mut app, f)).expect("draw");
            let inner = app.layout().plot_inner;
            (
                u32::from(inner.x) * BLOCK_W,
                u32::from(inner.y) * BLOCK_H,
                u32::from(inner.width) * BLOCK_W,
                u32::from(inner.height) * BLOCK_H,
            )
        }
    };
    assert!(
        px0 + pw <= fw && py0 + ph <= fh,
        "{}: plot region ({px0},{py0} {pw}×{ph}) exceeds frame ({fw}×{fh})",
        demo.name()
    );

    // Sample every 16th pixel of the plot region for hashing and differencing.
    let step = 16u32;
    let mut hashes: Vec<u64> = Vec::with_capacity(demo.frames());
    let mut diffs: Vec<f64> = Vec::with_capacity(demo.frames());
    let mut prev: Option<Vec<u8>> = None;
    let t0 = std::time::Instant::now();
    for i in 0..demo.frames() {
        let frame = demo.render_frame(i);
        assert_eq!(frame.len(), (fw as usize) * (fh as usize) * 3);
        let plot = plot_samples(&frame, fw, px0, py0, pw, ph, step);
        hashes.push(fnv1a(&plot));
        if let Some(prev) = &prev {
            let d: u64 = plot
                .iter()
                .zip(prev.iter())
                .map(|(a, b)| a.abs_diff(*b) as u64)
                .sum();
            diffs.push(d as f64 / plot.len() as f64);
        }
        prev = Some(plot);
    }
    // Loop closure: change from last frame back to first.
    let first = plot_samples(&demo.render_frame(0), fw, px0, py0, pw, ph, step);
    let last = plot_samples(
        &demo.render_frame(demo.frames() - 1),
        fw,
        px0,
        py0,
        pw,
        ph,
        step,
    );
    let loop_diff: f64 = first
        .iter()
        .zip(last.iter())
        .map(|(a, b)| a.abs_diff(*b) as f64)
        .sum::<f64>()
        / first.len() as f64;

    let distinct = {
        let mut h = hashes.clone();
        h.sort_unstable();
        h.dedup();
        h.len()
    };
    let mean_diff = diffs.iter().sum::<f64>() / diffs.len() as f64;
    let min_diff = diffs.iter().cloned().fold(f64::INFINITY, f64::min);
    let max_diff = diffs.iter().cloned().fold(f64::NEG_INFINITY, f64::max);

    let distinct_ok = distinct as f64 >= 0.9 * demo.frames() as f64;
    let motion_ok = mean_diff > 0.5;
    let loop_ok = loop_diff <= 2.0 * mean_diff.max(1.0);
    let ok = distinct_ok && motion_ok && loop_ok;

    println!(
        "[{}] {}: {}/{} distinct plot frames, mean Δ {mean_diff:.2}, range [{min_diff:.2}, {max_diff:.2}], loop Δ {loop_diff:.2} ({:.1}s)",
        if ok { "PASS" } else { "FAIL" },
        demo.name(),
        distinct,
        demo.frames(),
        t0.elapsed().as_secs_f64()
    );
    if !distinct_ok {
        println!("       FAIL: too few distinct plot frames (stalled animation?)");
    }
    if !motion_ok {
        println!("       FAIL: plot region is essentially static");
    }
    if !loop_ok {
        println!("       FAIL: loop does not close (last→first jump ≠ typical step)");
    }
    ok
}

/// Sample the plot region: channel sums of every `step`-th pixel, flattened.
fn plot_samples(frame: &[u8], fw: u32, px0: u32, py0: u32, pw: u32, ph: u32, step: u32) -> Vec<u8> {
    let mut out = Vec::new();
    for y in (py0..py0 + ph).step_by(step as usize) {
        for x in (px0..px0 + pw).step_by(step as usize) {
            let o = ((y * fw + x) * 3) as usize;
            out.extend_from_slice(&frame[o..o + 3]);
        }
    }
    out
}

fn fnv1a(data: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in data {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}
