//! Animated demo scenes for the README GIFs.
//!
//! Three scenes rendered frame-by-frame by `examples/animate.rs`:
//!
//! - **cube** — the 12 edges of a cube as parametric curves, rotated about
//!   the y axis by slider `a` and tilted about x by a fixed angle. The
//!   document is slider-driven, so it also animates live in the TUI (space).
//! - **accretion-disk** — shearing comet streaks in Keplerian
//!   differential rotation, drawn as parametric arcs. Expressions bake
//!   their coordinates as numeric literals, so the phase is frozen into
//!   the geometry per frame. Each streak's rotation is an integer multiple
//!   of the loop phase, so frame 72 lands on frame 0 exactly and the GIF
//!   closes.
//! - **harmonograph** — two coupled damped pendulums per axis; slider `p`
//!   drifts the phase of the second term on each axis (integer rates, so
//!   the loop closes exactly too). Slider-driven, animates live in the TUI.
//!
//! Frame counts and delays live here so the example, the tests, and the
//! README agree. GIF *encoding* deliberately lives in the example, not
//! here: the `image` crate's gif feature is a dev-dependency and must not
//! leak into the shipped binary.

use ratatui::{
    backend::TestBackend,
    buffer::{Buffer, Cell},
    style::Color,
    Terminal,
};
use std::cell::RefCell;
use std::collections::HashMap;

use crate::{App, CANVAS_BG, TEXT_COLOR};

/// Frames per seamless loop (shared by all scenes).
pub const DEMO_FRAMES: usize = 72;
/// Per-frame delay in milliseconds for the GIFs.
pub const DEMO_FRAME_MS: u32 = 50;
/// Headless render size: cells and pixel blocks. 8×16 blocks match the
/// 2:1 terminal-cell aspect `enforce_aspect` assumes, so the scenes look
/// undistorted in both the TUI and the GIF.
pub const DEMO_WIDTH: u16 = 100;
pub const DEMO_HEIGHT: u16 = 24;
/// Pixel size of one terminal cell in rasterised frames.
pub const BLOCK_W: u32 = 10;
pub const BLOCK_H: u32 = 20;

/// Pixel size of the embedded monospace font; the ~0.6 em JetBrains Mono
/// advance fits the cell width with a little letter-spacing.
const FONT_PX: f32 = 15.0;

/// Embedded JetBrains Mono (SIL OFL 1.1 — see `assets/fonts/OFL.txt`).
const FONT_BYTES: &[u8] = include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf");

/// Demo-frame row stride and image height in pixels.
const DEMO_ROW_PX: u32 = DEMO_WIDTH as u32 * BLOCK_W;
const DEMO_IMG_H: u32 = DEMO_HEIGHT as u32 * BLOCK_H;

const TAU: f64 = std::f64::consts::TAU;

/// Parameter value for frame `n` of a scene that sweeps one full turn
/// (2π) per loop. Frame 0 and frame `DEMO_FRAMES` are identical by
/// construction.
pub fn frame_angle(frame: usize, frames: usize) -> f64 {
    TAU * (frame as f64) / (frames as f64)
}

// ---------------------------------------------------------------------------
// Rotating cube
// ---------------------------------------------------------------------------

/// Tilt about the x axis, radians (fixed; the spin slider is `a`).
const CUBE_TILT: f64 = 0.55;
/// Vertex offset from the origin.
const CUBE_HALF: f64 = 0.85;

/// One cube edge: the two endpoints it joins.
type Edge = ((f64, f64, f64), (f64, f64, f64));

/// The 12 edges of the cube as vertex pairs: vertices differing in exactly
/// one coordinate.
fn cube_edges() -> Vec<Edge> {
    let s = CUBE_HALF;
    let v = [
        (-s, -s, -s),
        (s, -s, -s),
        (s, s, -s),
        (-s, s, -s),
        (-s, -s, s),
        (s, -s, s),
        (s, s, s),
        (-s, s, s),
    ];
    let mut edges = Vec::new();
    for i in 0..8 {
        for j in (i + 1)..8 {
            let diff = usize::from(v[i].0 != v[j].0)
                + usize::from(v[i].1 != v[j].1)
                + usize::from(v[i].2 != v[j].2);
            if diff == 1 {
                edges.push((v[i], v[j]));
            }
        }
    }
    edges
}

/// Document for the rotating-cube scene: 12 parametric edges sharing the
/// rotation slider `a`, equal aspect on. Advance with [`set_cube_angle`].
pub fn cube_document() -> App {
    let mut app = App::default();
    app.delete_last(); // drop the seeded sin(x)
    app.equal_aspect = true;
    app.viewport.x_min = -2.8;
    app.viewport.x_max = 2.8;
    let (cos_b, sin_b) = (CUBE_TILT.cos(), CUBE_TILT.sin());
    for ((x1, y1, z1), (x2, y2, z2)) in cube_edges() {
        // Each coordinate is linear in the curve parameter t over [0, 1].
        let ux = format!("({x1:.3} + t*{:.3})", x2 - x1);
        let uy = format!("({y1:.3} + t*{:.3})", y2 - y1);
        let uz = format!("({z1:.3} + t*{:.3})", z2 - z1);
        // Rotate about y by `a`, tilt about x by the fixed angle, drop z
        // (orthographic projection).
        let rx = format!("({ux})*cos(a) + ({uz})*sin(a)");
        let rz = format!("(-({ux})*sin(a) + ({uz})*cos(a))");
        let ry = format!("({uy})*{cos_b:.5} - {rz}*{sin_b:.5}");
        let input = format!("({rx}, {ry}) [0, 1]");
        app.add_expression(&input).expect("cube edge parses");
    }
    app.set_suppress_undo(true); // the frame loop rewrites `a` every frame
    app
}

/// Set the cube rotation slider (radians).
pub fn set_cube_angle(app: &mut App, angle: f64) {
    app.set_param("a", angle);
}

// ---------------------------------------------------------------------------
// Accretion disk
// ---------------------------------------------------------------------------

/// Heat-ramp colours, innermost ring first.
const DISK_HEAT: [(u8, u8, u8); 8] = [
    (255, 255, 255), // photon ring — white hot
    (255, 236, 170),
    (255, 200, 100),
    (255, 150, 65),
    (250, 100, 45),
    (215, 60, 40),
    (165, 35, 38),
    (110, 22, 30),
];

/// One shearing comet streak as a parametric arc: head at angle `base`,
/// sweeping `width` radians as the parameter t runs 0→1, with the tail
/// twisting `twist` of the radius inward so the streak reads as a sheared
/// spiral arm rather than a plain arc. The asymmetry is what keeps the
/// rotation visible at every radius — evenly-spaced dot rings alias: a
/// step of one ring-symmetry per frame maps the ring onto itself and
/// freezes the image.
fn streak_expression(r: f64, base: f64, width: f64, twist: f64) -> String {
    // Reduce mod 2π before formatting: at the loop-closing frame the base
    // angle carries a TAU·q offset, and an unreduced literal (18.84956 vs
    // 0.00000) differs from frame 0 by rounding ulps that can flip a
    // braille cell sitting on a boundary. Reduced, both frames bake the
    // identical string and the loop closes exactly.
    let base = base.rem_euclid(TAU);
    let rr = format!("{r:.4}*(1-{twist:.3}*t)");
    let th = format!("{base:.5}+{width:.5}*t");
    format!("({rr}*cos({th}), {rr}*sin({th})) [0, 1]")
}

/// Add one streak curve in `color`.
fn add_streak(app: &mut App, r: f64, base: f64, width: f64, twist: f64, color: (u8, u8, u8)) {
    app.add_expression(&streak_expression(r, base, width, twist))
        .expect("disk streak parses");
    let idx = app.curves.len() - 1;
    app.curves[idx].color = Color::Rgb(color.0, color.1, color.2);
}

/// Document for the accretion-disk scene at phase `phase` (radians): a
/// white-hot photon ring plus seven heat-ramped bands of shearing comet
/// streaks in Keplerian differential rotation. Rebuild per frame — the
/// parametric expressions bake their coordinates as numeric literals.
///
/// Loop closure: every streak's angular offset is `phase · q` with `q` an
/// integer, and `phase` advances by exactly 2π per loop, so frame 72 lands
/// on frame 0 exactly. The streaks are deliberately asymmetric (varied
/// widths, twisted tails) so the shear stays visible at every radius.
pub fn accretion_disk_document(phase: f64) -> App {
    let mut app = App::default();
    app.delete_last();
    app.equal_aspect = true;
    // x span chosen so the vertical extent (the binding constraint at
    // 24 rows) just fits the outermost streak — maximises on-screen disc.
    app.viewport.x_min = -4.45;
    app.viewport.x_max = 4.45;

    const R_IN: f64 = 0.35;
    const R_OUT: f64 = 2.2;
    const BANDS: usize = 7;
    const STREAKS: usize = 4;

    // Photon ring: twelve white comet dashes on the innermost orbit, the
    // fastest material (q = 4 → 20°/frame).
    for d in 0..12 {
        add_streak(
            &mut app,
            0.30,
            TAU * d as f64 / 12.0 + phase * 4.0,
            TAU / 30.0,
            0.0,
            DISK_HEAT[0],
        );
    }

    // Seven heat-ramped bands. Each carries four comet streaks on two
    // concentric rows; streak widths vary within a band (no two match),
    // and the per-band rotation quantum follows Kepler's r^-3/2 law, so
    // the disc shears differentially — inner bands lap the outer ones.
    for (k, &heat) in DISK_HEAT.iter().enumerate().skip(1).take(BANDS) {
        let frac = (k - 1) as f64 / (BANDS as f64 - 1.0);
        let r = R_IN * (R_OUT / R_IN).powf(frac);
        let q = 1 + (2.2 * (R_IN / r).powf(1.5)).round() as usize;
        for s in 0..STREAKS {
            // Deterministic width spread {13°, 18°, 23°, 28°}, shuffled
            // per band so the streak pattern has no rotational symmetry.
            let width = TAU * (13.0 + 5.0 * ((s * 3 + k) % 4) as f64) / 360.0;
            let base = TAU * s as f64 / STREAKS as f64 + phase * q as f64;
            add_streak(&mut app, r * 0.96, base, width, 0.06, heat);
            add_streak(&mut app, r * 1.04, base, width, 0.06, heat);
        }
    }
    app.set_suppress_undo(true);
    app
}

// ---------------------------------------------------------------------------
// Harmonograph
// ---------------------------------------------------------------------------

/// Document for the damped-harmonograph scene: two coupled pendulums per
/// axis, slider `p` drifting the phase of the second term on each axis.
/// Advance with [`set_harm_phase`].
pub fn harmonograph_document() -> App {
    let mut app = App::default();
    app.delete_last();
    app.equal_aspect = true;
    app.viewport.x_min = -5.4;
    app.viewport.x_max = 5.4;
    // Near-commensurate frequencies (2.0 vs 3.0, 3.01 vs 4.0) give slow
    // beats; the damping winds the figure into the centre.
    let x = "2.4*sin(2.0*t)*exp(-0.028*t) + 1.8*sin(3.0*t + p)*exp(-0.045*t)";
    let y = "1.6*sin(3.01*t + p)*exp(-0.032*t) + 1.2*sin(4.0*t)*exp(-0.050*t)";
    app.add_expression(&format!("({x}, {y}) [0, 40]"))
        .expect("harmonograph parses");
    app.set_suppress_undo(true);
    app
}

/// Set the harmonograph phase slider (radians).
pub fn set_harm_phase(app: &mut App, phase: f64) {
    app.set_param("p", phase);
}

// ---------------------------------------------------------------------------
// Scene registry + headless rendering
// ---------------------------------------------------------------------------

/// A demo scene: name, one-line blurb, and a builder that returns the
/// document for one frame of the loop.
pub struct DemoScene {
    pub name: &'static str,
    pub blurb: &'static str,
    /// Frames per seamless loop.
    pub frames: usize,
    /// Build the document showing frame `frame` of the loop.
    pub build: fn(frame: usize) -> App,
}

fn cube_scene_build(frame: usize) -> App {
    let mut app = cube_document();
    set_cube_angle(&mut app, frame_angle(frame, DEMO_FRAMES));
    app
}

fn disk_scene_build(frame: usize) -> App {
    accretion_disk_document(frame_angle(frame, DEMO_FRAMES))
}

fn harm_scene_build(frame: usize) -> App {
    let mut app = harmonograph_document();
    set_harm_phase(&mut app, frame_angle(frame, DEMO_FRAMES));
    app
}

/// All scenes, in README order.
pub const SCENES: &[DemoScene] = &[
    DemoScene {
        name: "cube",
        blurb: "rotating cube wireframe — 12 parametric edges, one rotation slider",
        frames: DEMO_FRAMES,
        build: cube_scene_build,
    },
    DemoScene {
        name: "accretion-disk",
        blurb: "black-hole accretion disk — Keplerian shearing streaks, exact loop",
        frames: DEMO_FRAMES,
        build: disk_scene_build,
    },
    DemoScene {
        name: "harmonograph",
        blurb: "damped harmonograph — two coupled pendulums per axis, drifting phase",
        frames: DEMO_FRAMES,
        build: harm_scene_build,
    },
];

/// Rasterised frame size in bytes: `DEMO_WIDTH*BLOCK_W × DEMO_HEIGHT*BLOCK_H`
/// pixels, three bytes each.
pub fn px_size() -> usize {
    (u32::from(DEMO_WIDTH) * BLOCK_W * u32::from(DEMO_HEIGHT) * BLOCK_H * 3) as usize
}

/// One rasterised glyph: coverage bitmap plus its placement inside the cell.
struct Glyph {
    w: usize,
    h: usize,
    /// X offset of the bitmap's left edge from the cell's left edge.
    dx: i32,
    /// Y offset of the bitmap's top edge from the cell's top edge.
    dy: i32,
    /// Coverage, row-major top-to-bottom, 0-255.
    cov: Vec<u8>,
}

/// Lazily rasterised glyph cache over the embedded JetBrains Mono (SIL
/// OFL 1.1 — see `assets/fonts/OFL.txt`). Coverage is colour-independent,
/// so each glyph rasterises once and is tinted at blit time.
struct GlyphCache {
    glyphs: HashMap<char, Option<Glyph>>,
}

impl GlyphCache {
    fn new() -> Self {
        Self {
            glyphs: HashMap::new(),
        }
    }

    fn font() -> &'static fontdue::Font {
        static FONT: std::sync::OnceLock<fontdue::Font> = std::sync::OnceLock::new();
        FONT.get_or_init(|| {
            fontdue::Font::from_bytes(
                FONT_BYTES,
                fontdue::FontSettings {
                    scale: FONT_PX,
                    ..Default::default()
                },
            )
            .expect("embedded JetBrains Mono parses")
        })
    }

    /// Rasterise `ch` on first use; blank and unmapped chars cache as None.
    fn get(&mut self, ch: char) -> Option<&Glyph> {
        if let std::collections::hash_map::Entry::Vacant(slot) = self.glyphs.entry(ch) {
            let font = Self::font();
            let (m, cov) = font.rasterize(ch, FONT_PX);
            let glyph = if cov.is_empty() {
                None
            } else {
                // Centre the advance width in the cell and the em box
                // vertically; fontdue bitmaps are top-to-bottom and `ymin`
                // is the bottom-most ink edge relative to the baseline.
                let lm = font
                    .horizontal_line_metrics(FONT_PX)
                    .expect("horizontal line metrics");
                let baseline = (BLOCK_H as f32 - (lm.ascent - lm.descent)) / 2.0 + lm.ascent;
                let dy = baseline as i32 - (m.ymin + m.height as i32);
                let dx = ((BLOCK_W as f32 - m.advance_width) / 2.0).round() as i32;
                Some(Glyph {
                    w: m.width,
                    h: m.height,
                    dx,
                    dy,
                    cov,
                })
            };
            slot.insert(glyph);
        }
        self.glyphs.get(&ch).and_then(|g| g.as_ref())
    }
}

/// Render `app` headlessly and rasterise the buffer to RGB pixels: every
/// cell gets its background, then its glyph is drawn into it — text and
/// box drawing through the embedded font, braille as anti-aliased dots.
/// Two passes: backgrounds first, then all glyphs, so ink that overshoots
/// a cell edge (box-drawing connectors) blends onto already-filled
/// neighbours instead of being painted over. Returns [`px_size`] bytes.
pub fn frame_to_rgb(app: &mut App) -> Vec<u8> {
    let mut term = Terminal::new(TestBackend::new(DEMO_WIDTH, DEMO_HEIGHT)).expect("backend");
    term.draw(|f| crate::render(app, f)).expect("draw");
    let buf = term.backend().buffer().clone();
    let mut px = vec![0u8; px_size()];
    for y in 0..DEMO_HEIGHT {
        for x in 0..DEMO_WIDTH {
            let (_, bg) = cell_colors(&buf[(x, y)]);
            fill_cell(&mut px, x as u32, y as u32, bg);
        }
    }
    let mut cache = GlyphCache::new();
    for y in 0..DEMO_HEIGHT {
        for x in 0..DEMO_WIDTH {
            let cell = &buf[(x, y)];
            let Some(ch) = cell.symbol().chars().next() else {
                continue;
            };
            if ch == ' ' {
                continue;
            }
            let (fg, _) = cell_colors(cell);
            if (0x2800..=0x28FF).contains(&u32::from(ch)) {
                draw_braille(&mut px, x as u32, y as u32, ch, fg);
            } else {
                blit_glyph(&mut cache, &mut px, x as u32, y as u32, ch, fg);
            }
        }
    }
    px
}

/// Resolve one cell to (foreground, background): drawn glyphs take their
/// foreground (theme text colour on Reset); backgrounds take the canvas
/// colour on Reset. Named ANSI colours get Catppuccin values via [`rgb_of`].
fn cell_colors(cell: &Cell) -> ((u8, u8, u8), (u8, u8, u8)) {
    let fg = if matches!(cell.fg, Color::Reset) {
        rgb_of(TEXT_COLOR)
    } else {
        rgb_of(cell.fg)
    };
    let bg = if matches!(cell.bg, Color::Reset) {
        rgb_of(CANVAS_BG)
    } else {
        rgb_of(cell.bg)
    };
    (fg, bg)
}

/// Fill one cell's pixel rectangle with a solid colour (demo geometry).
fn fill_cell(px: &mut [u8], cx: u32, cy: u32, rgb: (u8, u8, u8)) {
    fill_cell_at(px, DEMO_ROW_PX, cx, cy, rgb);
}

/// Fill one cell's pixel rectangle at an arbitrary row stride (the region
/// cropper rasterises export-sized plots with their own stride).
fn fill_cell_at(px: &mut [u8], row_px: u32, cx: u32, cy: u32, rgb: (u8, u8, u8)) {
    for dy in 0..BLOCK_H {
        let row = ((cy * BLOCK_H + dy) * row_px) as usize;
        for dx in 0..BLOCK_W {
            let off = (row + (cx * BLOCK_W + dx) as usize) * 3;
            px[off] = rgb.0;
            px[off + 1] = rgb.1;
            px[off + 2] = rgb.2;
        }
    }
}

/// Alpha-blend `fg` over the pixel at `off` by coverage `a` (0..=1).
fn blend_at(px: &mut [u8], off: usize, fg: (u8, u8, u8), a: f32) {
    px[off] = blend_chan(px[off], fg.0, a);
    px[off + 1] = blend_chan(px[off + 1], fg.1, a);
    px[off + 2] = blend_chan(px[off + 2], fg.2, a);
}

fn blend_chan(bg: u8, fg: u8, a: f32) -> u8 {
    (bg as f32 * (1.0 - a) + fg as f32 * a).round() as u8
}

/// Blit a cached font glyph into cell (cx, cy), tinted `fg` (demo geometry).
fn blit_glyph(cache: &mut GlyphCache, px: &mut [u8], cx: u32, cy: u32, ch: char, fg: (u8, u8, u8)) {
    blit_glyph_at(cache, px, DEMO_ROW_PX, cx, cy, ch, fg);
}

/// Blit a cached font glyph into cell (cx, cy) at an arbitrary row stride.
fn blit_glyph_at(
    cache: &mut GlyphCache,
    px: &mut [u8],
    row_px: u32,
    cx: u32,
    cy: u32,
    ch: char,
    fg: (u8, u8, u8),
) {
    let img_h = px.len() / (3 * row_px as usize);
    let Some(g) = cache.get(ch) else { return };
    for row in 0..g.h {
        let y = (cy * BLOCK_H) as i32 + g.dy + row as i32;
        if y < 0 || y >= img_h as i32 {
            continue;
        }
        for col in 0..g.w {
            let cov = g.cov[row * g.w + col];
            if cov == 0 {
                continue;
            }
            let x = (cx * BLOCK_W) as i32 + g.dx + col as i32;
            if x < 0 || x >= row_px as i32 {
                continue;
            }
            blend_at(
                px,
                ((y as usize) * row_px as usize + x as usize) * 3,
                fg,
                cov as f32 / 255.0,
            );
        }
    }
}

/// Draw one braille cell (U+2800..U+28FF) as anti-aliased dots: a 2×4 dot
/// grid where bits 0-7 are dots 1-8 — left column top-to-bottom dots
/// 1, 2, 3, 7, right column 4, 5, 6, 8.
fn draw_braille(px: &mut [u8], cx: u32, cy: u32, ch: char, fg: (u8, u8, u8)) {
    draw_braille_at(px, DEMO_ROW_PX, cx, cy, ch, fg);
}

/// Draw one braille cell at an arbitrary row stride.
fn draw_braille_at(px: &mut [u8], row_px: u32, cx: u32, cy: u32, ch: char, fg: (u8, u8, u8)) {
    let bits = u32::from(ch) - 0x2800;
    if bits == 0 {
        return;
    }
    const DOTS: [(u32, u32, u32); 8] = [
        (0, 0, 0),
        (1, 0, 1),
        (2, 0, 2),
        (6, 0, 3),
        (3, 1, 0),
        (4, 1, 1),
        (5, 1, 2),
        (7, 1, 3),
    ];
    let img_h = px.len() / (3 * row_px as usize);
    let cell_w = BLOCK_W as f32;
    let cell_h = BLOCK_H as f32;
    let radius = 1.7f32;
    for (bit, col, row) in DOTS {
        if bits & (1 << bit) == 0 {
            continue;
        }
        let center_x = cx as f32 * cell_w + (col as f32 + 0.5) * cell_w / 2.0;
        let center_y = cy as f32 * cell_h + (row as f32 + 0.5) * cell_h / 4.0;
        let x0 = (center_x - radius - 1.0).max(0.0) as usize;
        let x1 = (center_x + radius + 1.0).min(row_px as f32 - 1.0) as usize;
        let y0 = (center_y - radius - 1.0).max(0.0) as usize;
        let y1 = (center_y + radius + 1.0).min(img_h as f32 - 1.0) as usize;
        for py in y0..=y1 {
            for px_x in x0..=x1 {
                let dist = (((px_x as f32 + 0.5) - center_x).powi(2)
                    + ((py as f32 + 0.5) - center_y).powi(2))
                .sqrt();
                let cov = (radius + 0.5 - dist).clamp(0.0, 1.0);
                if cov > 0.0 {
                    blend_at(px, (py * row_px as usize + px_x) * 3, fg, cov);
                }
            }
        }
    }
}

/// Best-effort RGB for a ratatui colour (the theme and palette only use
/// [`Color::Rgb`]; the ANSI fallbacks cover status-bar stragglers).
fn rgb_of(c: Color) -> (u8, u8, u8) {
    match c {
        Color::Reset => (0, 0, 0),
        Color::Black => (0, 0, 0),
        Color::Red => (243, 139, 168),
        Color::LightRed => (243, 139, 168),
        Color::Green => (166, 227, 161),
        Color::LightGreen => (166, 227, 161),
        Color::Yellow => (249, 226, 175),
        Color::LightYellow => (249, 226, 175),
        Color::Blue => (137, 180, 250),
        Color::LightBlue => (137, 180, 250),
        Color::Magenta => (245, 194, 231),
        Color::LightMagenta => (245, 194, 231),
        Color::Cyan => (148, 226, 213),
        Color::LightCyan => (148, 226, 213),
        Color::White => (205, 214, 244),
        Color::Gray => (108, 112, 134),
        Color::DarkGray => (108, 112, 134),
        Color::Rgb(r, g, b) => (r, g, b),
        _ => (205, 214, 244),
    }
}

// ===========================================================================
// Flagship export pipeline — TWO-SOURCE INTERFERENCE and MANDELBROT DEEP ZOOM
// ===========================================================================
//
// The flagship demos export at 1440×810 (README hero size): a composited
// shell (title, formula, legend, indicators) around a 1420×700 plot region.
// The interference plot goes through Graphrat's real implicit-equation
// parser, marching squares and curve renderer (an App drawn at 142×35 cells
// and cropped to the plot interior); the Mandelbrot plot is rendered by the
// shared escape-time renderer in [`crate::fractal`].

use crate::fractal::{self, FractalKind, FractalState, Palette};

/// Export shell geometry (pixels).
pub const EXPORT_W: u32 = 1440;
pub const EXPORT_H: u32 = 810;
/// Plot region inside the shell (pixels); exactly 142×35 demo cells.
pub const PLOT_W: u32 = 1420;
pub const PLOT_H: u32 = 700;
pub const PLOT_X: u32 = 10;
pub const PLOT_Y: u32 = 55;
/// Cell grid that rasterises to exactly PLOT_W×PLOT_H. The TUI chrome costs
/// cells: header + status rows above/below the body, and a 1-cell border
/// around the plot itself; [`render_plot_crop`] crops only the interior.
/// So the render grid is PLOT cells + 2 wide, + 4 tall.
pub const PLOT_CELLS_W: u16 = 144;
pub const PLOT_CELLS_H: u16 = 39;

/// Catppuccin-inspired flagship palette.
const SHELL_BG: (u8, u8, u8) = (17, 17, 27); // crust
const SHELL_PANEL: (u8, u8, u8) = (24, 24, 37); // mantle
const SHELL_BORDER: (u8, u8, u8) = (69, 71, 90); // surface1
const SHELL_TEXT: (u8, u8, u8) = (205, 214, 244); // text
const SHELL_MUTED: (u8, u8, u8) = (166, 173, 200); // subtext
const SHELL_GOLD: (u8, u8, u8) = (249, 226, 175); // yellow
const CREST_CYAN: (u8, u8, u8) = (137, 220, 235); // sky — positive crest
const CREST_BRIGHT: (u8, u8, u8) = (148, 226, 213); // teal — bright crest
const TROUGH_LAV: (u8, u8, u8) = (180, 190, 254); // lavender — negative trough
const TROUGH_VIOLET: (u8, u8, u8) = (203, 166, 247); // mauve — deep trough
const EMITTER_GOLD: (u8, u8, u8) = (249, 226, 175); // source points

/// Rasterise a cell region of a rendered buffer to RGB24, region-relative.
/// Same glyph/braille pipeline as [`frame_to_rgb`], but for an arbitrary
/// cell rectangle — used to crop the plot interior out of a full render.
fn region_rgb(buf: &Buffer, rx: u16, ry: u16, rw: u16, rh: u16) -> Vec<u8> {
    let row_px = u32::from(rw) * BLOCK_W;
    let img_h = u32::from(rh) * BLOCK_H;
    let mut px = vec![0u8; (row_px as usize) * (img_h as usize) * 3];
    // Pass 1: cell backgrounds.
    for cy in ry..ry + rh {
        for cx in rx..rx + rw {
            let (_, bg) = cell_colors(&buf[(cx, cy)]);
            fill_cell_at(&mut px, row_px, u32::from(cx - rx), u32::from(cy - ry), bg);
        }
    }
    // Pass 2: glyphs and braille (two-pass composition: ink overshooting a
    // cell edge blends onto filled neighbours, never over blank canvas).
    let mut cache = GlyphCache::new();
    for cy in ry..ry + rh {
        for cx in rx..rx + rw {
            let cell = &buf[(cx, cy)];
            let Some(ch) = cell.symbol().chars().next() else {
                continue;
            };
            if ch == ' ' {
                continue;
            }
            let (fg, _) = cell_colors(cell);
            if (0x2800..=0x28FF).contains(&u32::from(ch)) {
                draw_braille_at(
                    &mut px,
                    row_px,
                    u32::from(cx - rx),
                    u32::from(cy - ry),
                    ch,
                    fg,
                );
            } else {
                blit_glyph_at(
                    &mut cache,
                    &mut px,
                    row_px,
                    u32::from(cx - rx),
                    u32::from(cy - ry),
                    ch,
                    fg,
                );
            }
        }
    }
    px
}

/// Render `app` at `cells_w × cells_h` and crop the plot interior (grid,
/// curves, tick labels — no TUI chrome) to RGB24. Pass
/// `PLOT_CELLS_W × PLOT_CELLS_H` for exactly `PLOT_W × PLOT_H` pixels.
pub fn render_plot_crop(app: &mut App, cells_w: u16, cells_h: u16) -> Vec<u8> {
    let mut term = Terminal::new(TestBackend::new(cells_w, cells_h)).expect("backend");
    term.draw(|f| crate::render(app, f)).expect("draw");
    let buf = term.backend().buffer().clone();
    let inner = app.layout().plot_inner;
    region_rgb(&buf, inner.x, inner.y, inner.width, inner.height)
}

// ---------------------------------------------------------------------------
// Shell compositing (title bar, plot border, formula footer, indicators)
// ---------------------------------------------------------------------------

/// One rasterised shell glyph at an arbitrary pixel size: coverage bitmap
/// plus placement relative to the text baseline and pen position.
#[derive(Clone)]
struct ShellGlyph {
    w: usize,
    h: usize,
    /// Left side bearing: bitmap left edge relative to the pen x.
    xmin: i32,
    /// Bitmap top edge relative to the baseline.
    top: i32,
    cov: Vec<u8>,
    advance: f32,
}

thread_local! {
    /// Shell fonts by pixel size, paired with their line ascent.
    static SHELL_FONTS: RefCell<HashMap<u32, (fontdue::Font, f32)>> = RefCell::new(HashMap::new());
    /// Rasterised shell glyphs keyed by (char, pixel size).
    static SHELL_GLYPHS: RefCell<HashMap<(char, u32), ShellGlyph>> = RefCell::new(HashMap::new());
}

fn shell_font_entry(px: u32) -> (fontdue::Font, f32) {
    SHELL_FONTS.with(|fonts| {
        let mut fonts = fonts.borrow_mut();
        fonts
            .entry(px)
            .or_insert_with(|| {
                let font = fontdue::Font::from_bytes(FONT_BYTES, fontdue::FontSettings::default())
                    .expect("embedded JetBrains Mono parses");
                let lm = font
                    .horizontal_line_metrics(px as f32)
                    .expect("line metrics at export size");
                (font, lm.ascent)
            })
            .clone()
    })
}

fn shell_glyph(ch: char, px: u32) -> Option<ShellGlyph> {
    if let Some(g) = SHELL_GLYPHS.with(|cache| cache.borrow().get(&(ch, px)).cloned()) {
        return Some(g);
    }
    let (font, _ascent) = shell_font_entry(px);
    let (m, cov) = font.rasterize(ch, px as f32);
    if cov.is_empty() {
        return None;
    }
    let g = ShellGlyph {
        w: m.width,
        h: m.height,
        xmin: m.xmin,
        top: -(m.ymin + m.height as i32),
        cov,
        advance: m.advance_width,
    };
    SHELL_GLYPHS.with(|cache| cache.borrow_mut().insert((ch, px), g.clone()));
    Some(g)
}

/// A composited export frame: flat-colour shell + pasted plot + text.
pub struct Shell {
    px: Vec<u8>,
    pub w: u32,
    pub h: u32,
}

impl Shell {
    pub fn new(w: u32, h: u32) -> Self {
        let mut px = vec![0u8; (w as usize) * (h as usize) * 3];
        fill_rgb(&mut px, w, h, SHELL_BG);
        Self { px, w, h }
    }

    /// Paste an RGB24 image at (x, y), clipped to the shell bounds.
    pub fn paste(&mut self, x: u32, y: u32, src: &[u8], sw: u32, sh: u32) {
        for row in 0..sh {
            let dy = y + row;
            if dy >= self.h {
                break;
            }
            for col in 0..sw {
                let dx = x + col;
                if dx >= self.w {
                    break;
                }
                let so = ((row * sw + col) * 3) as usize;
                let o = ((dy * self.w + dx) * 3) as usize;
                self.px[o..o + 3].copy_from_slice(&src[so..so + 3]);
            }
        }
    }

    /// Filled rectangle.
    pub fn bar(&mut self, x: u32, y: u32, w: u32, h: u32, rgb: (u8, u8, u8)) {
        for row in y..(y + h).min(self.h) {
            for col in x..(x + w).min(self.w) {
                let o = ((row * self.w + col) * 3) as usize;
                self.px[o..o + 3].copy_from_slice(&[rgb.0, rgb.1, rgb.2]);
            }
        }
    }

    /// 1px outlined rectangle.
    pub fn rect(&mut self, x: u32, y: u32, w: u32, h: u32, rgb: (u8, u8, u8)) {
        self.bar(x, y, w, 1, rgb);
        self.bar(x, y + h - 1, w, 1, rgb);
        self.bar(x, y, 1, h, rgb);
        self.bar(x + w - 1, y, 1, h, rgb);
    }

    /// Width of `s` rendered at `px` size, in pixels.
    pub fn text_width(&self, px: u32, s: &str) -> u32 {
        let mut w = 0.0f32;
        for ch in s.chars() {
            if ch == ' ' {
                w += px as f32 * 0.6;
                continue;
            }
            w += shell_glyph(ch, px).map_or(px as f32 * 0.6, |g| g.advance);
        }
        w.round() as u32
    }

    /// Blit `s` with its baseline at `y + ascent`, top-left-ish at (x, y);
    /// glyphs alpha-blend over whatever is already there. Returns the pen
    /// x after the last glyph.
    pub fn text(&mut self, x: u32, y: u32, px: u32, s: &str, rgb: (u8, u8, u8)) -> u32 {
        let (_font, ascent) = shell_font_entry(px);
        let baseline = y as i32 + ascent as i32;
        let mut cx = x as i32;
        for ch in s.chars() {
            if ch == ' ' {
                cx += (px as f32 * 0.6).round() as i32;
                continue;
            }
            if let Some(g) = shell_glyph(ch, px) {
                for row in 0..g.h {
                    let py = baseline + g.top + row as i32;
                    if py < 0 || py >= self.h as i32 {
                        continue;
                    }
                    for col in 0..g.w {
                        let cov = g.cov[row * g.w + col];
                        if cov == 0 {
                            continue;
                        }
                        let dx = cx + g.xmin + col as i32;
                        if dx < 0 || dx >= self.w as i32 {
                            continue;
                        }
                        blend_at(
                            &mut self.px,
                            ((py * self.w as i32 + dx) as usize) * 3,
                            rgb,
                            cov as f32 / 255.0,
                        );
                    }
                }
                cx += g.advance.round() as i32;
            } else {
                cx += (px as f32 * 0.6).round() as i32;
            }
        }
        cx as u32
    }

    /// Right-aligned text: its right edge lands on `x_right`.
    pub fn text_right(&mut self, x_right: u32, y: u32, px: u32, s: &str, rgb: (u8, u8, u8)) {
        let w = self.text_width(px, s);
        self.text(x_right.saturating_sub(w), y, px, s, rgb);
    }

    pub fn finish(self) -> Vec<u8> {
        self.px
    }
}

fn fill_rgb(px: &mut [u8], w: u32, h: u32, rgb: (u8, u8, u8)) {
    for row in 0..h {
        for col in 0..w {
            let o = ((row * w + col) * 3) as usize;
            px[o..o + 3].copy_from_slice(&[rgb.0, rgb.1, rgb.2]);
        }
    }
}

// ---------------------------------------------------------------------------
// Demo 1 — two-source wave interference
// ---------------------------------------------------------------------------

/// Frames per seamless loop: one full revolution of the phase clock.
pub const INTERFERENCE_FRAMES: usize = 150;
/// Per-frame delay (ms): 150 × 40 ms = 6.0 s, 25 fps, loops seamlessly.
pub const INTERFERENCE_MS: u32 = 40;

/// Contour levels and their colours: bright cyan positive crests, lavender
/// and violet negative troughs.
const WAVE_LEVELS: &[(f64, (u8, u8, u8))] = &[
    (0.63, CREST_CYAN),
    (-0.63, TROUGH_LAV),
    (1.36, CREST_BRIGHT),
    (-1.36, TROUGH_VIOLET),
];

/// The interference document at phase time `t`: sources at (±3, 0),
/// `p = 2t`, `q = 1.35·sin(t)`. Four contour levels of
/// `cos(3r1 − p) + cos(3r2 − p + q)` plus the two gold source points,
/// rendered by Graphrat's implicit-equation marching squares.
pub fn interference_document(t: f64) -> App {
    let mut app = App::default();
    app.delete_last(); // drop the seeded sin(x)
    app.equal_aspect = true;
    app.sidebar_visible = false;
    app.viewport.x_min = -8.0;
    app.viewport.x_max = 8.0;
    app.viewport.y_min = -4.0;
    app.viewport.y_max = 4.0;
    let p = 2.0 * t;
    let q = 1.35 * t.sin();
    for &(level, rgb) in WAVE_LEVELS {
        // Second source's phase is p − q, so the term reads
        // cos(3r2 − p + q) exactly as the caption and doc say. The old
        // `p + q` made it cos(3r2 − p − q) — the phase offset drifted the
        // wrong way (caught at t = π/2, away from phase zero where the
        // two agree).
        let expr = format!(
            "cos(3*sqrt((x+3)^2+y^2)-{p:.6}) + cos(3*sqrt((x-3)^2+y^2)-{:.6}) = {level}",
            p - q
        );
        app.add_expression(&expr)
            .unwrap_or_else(|e| panic!("contour must parse: {e}"));
        let idx = app.curves.len() - 1;
        app.curves[idx].color = Color::Rgb(rgb.0, rgb.1, rgb.2);
    }
    // The two gold emission points at the sources.
    app.add_expression("[(-3, 0), (3, 0)]")
        .expect("emitter points parse");
    app.curves.last_mut().expect("emitter curve").color =
        Color::Rgb(EMITTER_GOLD.0, EMITTER_GOLD.1, EMITTER_GOLD.2);
    app.set_suppress_undo(true);
    app
}

/// Export frame `i` of the interference demo: 1440×810 RGB24.
pub fn interference_frame(i: usize) -> Vec<u8> {
    let t = TAU * (i as f64) / (INTERFERENCE_FRAMES as f64);
    let mut app = interference_document(t);
    let plot = render_plot_crop(&mut app, PLOT_CELLS_W, PLOT_CELLS_H);
    let mut shell = Shell::new(EXPORT_W, EXPORT_H);
    // Header.
    shell.text(24, 14, 16, "GRAPH RAT", SHELL_GOLD);
    let logo_w = shell.text_width(16, "GRAPH RAT");
    shell.text(
        24 + logo_w + 18,
        15,
        17,
        "TWO-SOURCE WAVE INTERFERENCE",
        SHELL_TEXT,
    );
    // Plot border + image.
    shell.rect(PLOT_X - 2, PLOT_Y - 2, PLOT_W + 4, PLOT_H + 4, SHELL_BORDER);
    shell.paste(PLOT_X, PLOT_Y, &plot, PLOT_W, PLOT_H);
    // Footer: formula, colour legend, phase indicator.
    let formula = "z = cos(3r1 \u{2212} p) + cos(3r2 \u{2212} p + q),  r1 = |x \u{2212} s1|,  r2 = |x \u{2212} s2|";
    shell.text(24, 768, 13, formula, SHELL_MUTED);
    let mut lx = 24u32;
    let ly = 790u32;
    for (label, rgb) in [
        ("crest +0.63 / +1.36", CREST_CYAN),
        ("trough \u{2212}0.63 / \u{2212}1.36", TROUGH_LAV),
        ("sources s1, s2", EMITTER_GOLD),
    ] {
        shell.bar(lx, ly + 3, 8, 8, rgb);
        lx += 14;
        lx = shell.text(lx, ly, 11, label, SHELL_MUTED) + 26;
    }
    let p = 2.0 * t;
    let q = 1.35 * t.sin();
    let indicator = format!(
        "p = 2t = {:>3}°   q = {q:+.2}",
        (p.to_degrees().round() as i64).rem_euclid(360)
    );
    shell.text_right(EXPORT_W - 24, 776, 14, &indicator, SHELL_TEXT);
    shell.finish()
}

// ---------------------------------------------------------------------------
// Demo 2 — Mandelbrot deep zoom
// ---------------------------------------------------------------------------

/// Frames per loop: 200 inward (8 s at 25 fps) + 100 back out (4 s).
pub const MANDELBROT_FRAMES: usize = 300;
/// Per-frame delay (ms): 300 × 40 ms = 12.0 s.
pub const MANDELBROT_MS: u32 = 40;
/// Frames on the inward leg.
pub const MANDELBROT_FORWARD: usize = 200;
/// Peak magnification (the reference implementation's 2,048×).
pub const MANDELBROT_MAX_ZOOM: f64 = 2048.0;

/// Seahorse Valley target (the reference zoom location).
const ZOOM_TARGET_RE: f64 = -0.743255;
const ZOOM_TARGET_IM: f64 = 0.13133;
/// Starting viewport width (complex-plane span across the image).
const ZOOM_START_WIDTH: f64 = 3.2;

/// The deep-zoom view state for export frame `i`. The return leg mirrors the
/// inward leg's progress parameter, so the drift curve retraces itself and
/// frame `MANDELBROT_FRAMES` lands exactly on frame 0.
fn mandelbrot_state(i: usize) -> (FractalState, f64) {
    let zoom = fractal::zoom_phase(
        i,
        MANDELBROT_FORWARD,
        MANDELBROT_FRAMES,
        MANDELBROT_MAX_ZOOM,
    );
    // Shared with zoom_phase so the camera centre and the magnification
    // follow the same cosine-eased cycle (soft turnaround, seamless seam,
    // no replayed frames).
    let u = fractal::zoom_progress(i, MANDELBROT_FORWARD, MANDELBROT_FRAMES);
    let width = ZOOM_START_WIDTH / zoom;
    // Cinematic drift: a slow sinusoidal walk of the centre, so the descent
    // feels hand-flown rather than a locked dolly zoom. The walk is scaled
    // to the *current* viewport width: an absolute offset (~0.02 world) is
    // a gentle wobble at full view but 13x the viewport at 2048x zoom,
    // which flung the camera off the seahorse and froze the deep frames.
    let drift = 0.12 * width * u.powf(1.35) * (2.2 * TAU / 2.0 * u).sin();
    let center_im = ZOOM_TARGET_IM - drift;
    let st = FractalState {
        kind: FractalKind::Mandelbrot,
        center_re: ZOOM_TARGET_RE,
        center_im,
        width,
        iterations: FractalState::iter_for_zoom(width),
        palette: Palette::Deep,
        julia_re: -0.8,
        julia_im: 0.156,
        supersample: zoom > 4.0,
    };
    (st, zoom)
}

/// The Mandelbrot plot region for export frame `i`: 1420×700 RGB24.
pub fn mandelbrot_plot(i: usize) -> Vec<u8> {
    let (st, _) = mandelbrot_state(i);
    fractal::render(&st, PLOT_W, PLOT_H, 1, None)
}

/// Export frame `i` of the Mandelbrot demo: 1440×810 RGB24.
pub fn mandelbrot_frame(i: usize) -> Vec<u8> {
    let (st, zoom) = mandelbrot_state(i);
    let plot = fractal::render(&st, PLOT_W, PLOT_H, 1, None);
    let mut shell = Shell::new(EXPORT_W, EXPORT_H);
    // Header.
    shell.text(24, 14, 16, "GRAPH RAT", SHELL_GOLD);
    let logo_w = shell.text_width(16, "GRAPH RAT");
    shell.text(24 + logo_w + 18, 15, 17, "MANDELBROT DEEP ZOOM", SHELL_TEXT);
    // Plot border + image.
    shell.rect(PLOT_X - 2, PLOT_Y - 2, PLOT_W + 4, PLOT_H + 4, SHELL_BORDER);
    shell.paste(PLOT_X, PLOT_Y, &plot, PLOT_W, PLOT_H);
    // Footer: formula, magnification readout, subtle progress bar.
    let formula =
        "z(n+1) = z(n)^2 + c,  z(0) = 0    Seahorse Valley: c = \u{2212}0.743255 + 0.13133i";
    shell.text(24, 768, 13, formula, SHELL_MUTED);
    let mag = format!("magnification \u{00d7}{:.0}", zoom);
    shell.text_right(EXPORT_W - 24, 768, 14, &mag, SHELL_GOLD);
    let t = ((zoom - 1.0) / (MANDELBROT_MAX_ZOOM - 1.0)).clamp(0.0, 1.0);
    let bar_w = 240u32;
    let bx = EXPORT_W - 24 - bar_w;
    let by = 792u32;
    shell.bar(bx, by, bar_w, 3, SHELL_PANEL);
    shell.bar(bx, by, ((bar_w as f64) * t) as u32, 3, CREST_CYAN);
    shell.finish()
}

// ---------------------------------------------------------------------------
// Unified demo registry
// ---------------------------------------------------------------------------

/// A pixel-rendered flagship demo: frames are produced by a plain function
/// (no App/TUI involved), at [`EXPORT_W`]×[`EXPORT_H`].
pub struct FlagshipSpec {
    pub name: &'static str,
    pub blurb: &'static str,
    pub frames: usize,
    pub frame_ms: u32,
    /// Render export frame `i` to RGB24.
    pub render: fn(usize) -> Vec<u8>,
}

pub const INTERFERENCE: FlagshipSpec = FlagshipSpec {
    name: "interference",
    blurb: "two-source wave interference — animated phase-field contours from Graphrat's implicit-equation marching squares",
    frames: INTERFERENCE_FRAMES,
    frame_ms: INTERFERENCE_MS,
    render: interference_frame,
};

pub const MANDELBROT: FlagshipSpec = FlagshipSpec {
    name: "mandelbrot",
    blurb: "Mandelbrot deep zoom into Seahorse Valley — 2,048× logarithmic descent with a seamless return",
    frames: MANDELBROT_FRAMES,
    frame_ms: MANDELBROT_MS,
    render: mandelbrot_frame,
};

/// One entry in the official demo gallery: either an App-driven scene
/// rasterised through the terminal pipeline, or a pixel-rendered flagship.
pub enum Demo {
    App(&'static DemoScene),
    Flagship(&'static FlagshipSpec),
}

/// Every official demo, README order: the two flagships first, then the
/// classic terminal scenes.
pub const ALL_DEMOS: &[Demo] = &[
    Demo::Flagship(&MANDELBROT),
    Demo::Flagship(&INTERFERENCE),
    Demo::App(&SCENES[0]),
    Demo::App(&SCENES[1]),
    Demo::App(&SCENES[2]),
];

impl Demo {
    pub fn name(&self) -> &'static str {
        match self {
            Demo::App(s) => s.name,
            Demo::Flagship(s) => s.name,
        }
    }
    pub fn blurb(&self) -> &'static str {
        match self {
            Demo::App(s) => s.blurb,
            Demo::Flagship(s) => s.blurb,
        }
    }
    pub fn frames(&self) -> usize {
        match self {
            Demo::App(s) => s.frames,
            Demo::Flagship(s) => s.frames,
        }
    }
    pub fn frame_ms(&self) -> u32 {
        match self {
            Demo::App(_) => DEMO_FRAME_MS,
            Demo::Flagship(s) => s.frame_ms,
        }
    }
    /// Frame size in pixels (App scenes at demo size, flagships at export size).
    pub fn frame_size(&self) -> (u32, u32) {
        match self {
            Demo::App(_) => (DEMO_ROW_PX, DEMO_IMG_H),
            Demo::Flagship(_) => (EXPORT_W, EXPORT_H),
        }
    }
    /// Render frame `i` to RGB24.
    pub fn render_frame(&self, i: usize) -> Vec<u8> {
        match self {
            Demo::App(s) => frame_to_rgb(&mut (s.build)(i)),
            Demo::Flagship(s) => (s.render)(i),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::buffer::Buffer;

    /// Plot interior used for loop comparisons: the sidebar and the status
    /// bar echo slider values (which legitimately differ between frames),
    /// but everything right of the sidebar is pure plot.
    const PLOT_X0: u16 = 32;
    const PLOT_X1: u16 = DEMO_WIDTH - 1;
    const PLOT_Y0: u16 = 1;
    const PLOT_Y1: u16 = DEMO_HEIGHT - 1;

    fn render_frame(app: &mut App) -> Buffer {
        let mut term = Terminal::new(TestBackend::new(DEMO_WIDTH, DEMO_HEIGHT)).expect("backend");
        term.draw(|f| crate::render(app, f)).expect("draw");
        term.backend().buffer().clone()
    }

    /// Non-blank symbols in the plot interior only.
    fn plot_symbols(buf: &Buffer) -> Vec<String> {
        let mut out = Vec::new();
        for y in PLOT_Y0..PLOT_Y1 {
            for x in PLOT_X0..PLOT_X1 {
                let s = buf[(x, y)].symbol();
                if !s.is_empty() && s != " " {
                    out.push(s.to_string());
                }
            }
        }
        out
    }

    fn assert_loops_exactly(scene: &DemoScene) {
        let first = render_frame(&mut (scene.build)(0));
        let wrapped = render_frame(&mut (scene.build)(scene.frames));
        assert_eq!(
            plot_symbols(&first),
            plot_symbols(&wrapped),
            "{}: frame 0 and frame `frames` must be identical",
            scene.name
        );
    }

    #[test]
    fn cube_scene_renders_wireframe_and_loops() {
        let scene = SCENES.iter().find(|s| s.name == "cube").unwrap();
        let app = (scene.build)(0);
        assert_eq!(app.curves.len(), 12, "12 edges");
        let syms = plot_symbols(&render_frame(&mut (scene.build)(0)));
        // 12 edges × 1440 samples would overdraw heavily; even a sparse
        // projection should paint well over a hundred plot cells.
        assert!(syms.len() > 100, "cube too sparse: {} symbols", syms.len());
        assert_loops_exactly(scene);
    }

    #[test]
    fn disk_scene_renders_dense_points_and_loops() {
        let scene = SCENES.iter().find(|s| s.name == "accretion-disk").unwrap();
        let app = (scene.build)(0);
        assert_eq!(
            app.curves.len(),
            68,
            "photon dashes + 7 bands × 4 streaks × 2 rows"
        );
        let syms = plot_symbols(&render_frame(&mut (scene.build)(0)));
        // 68 connected streak arcs; even with overlaps the plot should
        // paint well over three hundred cells.
        assert!(syms.len() > 300, "disk too sparse: {} symbols", syms.len());
        assert_loops_exactly(scene);
    }

    #[test]
    fn harmonograph_scene_renders_and_loops() {
        let scene = SCENES.iter().find(|s| s.name == "harmonograph").unwrap();
        let app = (scene.build)(0);
        assert_eq!(app.curves.len(), 1);
        let syms = plot_symbols(&render_frame(&mut (scene.build)(0)));
        assert!(syms.len() > 200, "harmonograph too sparse");
        assert_loops_exactly(scene);
    }

    #[test]
    fn frame_to_rgb_rasterises_every_cell() {
        let mut app = cube_document();
        set_cube_angle(&mut app, 0.7);
        let px = frame_to_rgb(&mut app);
        assert_eq!(px.len(), px_size());
        // Stride/indexing regression: the v0.18.0 rasteriser wrote at
        // pixel_offset + 3*px instead of (pixel_offset + px) * 3, bleeding
        // neighbouring cells and leaving whole regions untouched. The canvas
        // and panel backgrounds are #11111b / #1e1e2e, so any pure black
        // pixel means an unwritten region.
        let black = px.chunks(3).filter(|p| p == &[0, 0, 0]).count();
        assert_eq!(black, 0, "{black} pure-black pixels — unwritten region");
        // Every drawn cell must actually paint ink somewhere in its block.
        let mut term = Terminal::new(TestBackend::new(DEMO_WIDTH, DEMO_HEIGHT)).expect("backend");
        term.draw(|f| crate::render(&mut app, f)).expect("draw");
        let buf = term.backend().buffer().clone();
        let row_px = u32::from(DEMO_WIDTH) * BLOCK_W;
        let mut inked = 0;
        for y in 0..DEMO_HEIGHT {
            for x in 0..DEMO_WIDTH {
                let cell = &buf[(x, y)];
                let sym = cell.symbol();
                if sym.is_empty() || sym == " " {
                    continue;
                }
                let (fg, bg) = cell_colors(cell);
                if fg == bg {
                    continue; // invisible by design
                }
                let mut differs = false;
                'outer: for dy in 0..BLOCK_H {
                    let row = ((y as u32 * BLOCK_H + dy) * row_px) as usize;
                    for dx in 0..BLOCK_W {
                        let off = (row + (x as u32 * BLOCK_W + dx) as usize) * 3;
                        if [px[off], px[off + 1], px[off + 2]] != [bg.0, bg.1, bg.2] {
                            differs = true;
                            break 'outer;
                        }
                    }
                }
                assert!(differs, "cell ({x},{y}) symbol {sym:?} drew no ink");
                inked += 1;
            }
        }
        assert!(inked > 500, "suspiciously few drawn cells: {inked}");
        // Anti-aliased glyphs and dots give the frame a real colour range.
        let mut distinct = std::collections::HashSet::new();
        for chunk in px.chunks(3) {
            distinct.insert([chunk[0], chunk[1], chunk[2]]);
            if distinct.len() > 8 {
                break;
            }
        }
        assert!(distinct.len() > 2, "frame looks flat");
    }

    #[test]
    fn glyph_cache_places_ink_inside_the_cell() {
        let mut cache = GlyphCache::new();
        assert!(cache.get(' ').is_none(), "space has no ink");
        for ch in ['A', 'x', 'p', 'q', '0', '{', '┼', '█', 'π', '·'] {
            let g = cache.get(ch).unwrap_or_else(|| panic!("{ch:?} rasterises"));
            assert!(g.w > 0 && g.h > 0);
            let top = g.dy;
            let bottom = g.dy + g.h as i32;
            // Box-drawing glyphs intentionally overshoot the em box so
            // they connect across cells; the blit clips at cell edges, so
            // a few px of bleed is expected and fine.
            assert!(
                top >= -3,
                "{ch:?}: ink starts far above the cell (dy={top})"
            );
            assert!(
                bottom <= BLOCK_H as i32 + 3,
                "{ch:?}: ink ends far below the cell ({bottom})"
            );
            assert!(
                g.dx >= -3 && g.dx + g.w as i32 <= BLOCK_W as i32 + 3,
                "{ch:?}: ink overflows the cell width"
            );
            assert!(g.cov.iter().any(|&c| c > 0), "{ch:?}: empty coverage");
        }
    }

    #[test]
    fn braille_dots_land_in_the_right_quadrants() {
        // All eight dots paint every quadrant of the cell.
        let mut px = vec![0u8; px_size()];
        draw_braille(&mut px, 1, 1, '\u{28FF}', (255, 80, 80));
        let row_px = u32::from(DEMO_WIDTH) * BLOCK_W;
        let ink = |x: u32, y: u32| {
            let o = ((y * row_px + x) as usize) * 3;
            px[o] > 100
        };
        let (cx, cy) = (10, 20); // cell (1, 1) origin
        assert!(ink(cx + 2, cy + 2), "top-left dot missing");
        assert!(ink(cx + 7, cy + 7), "mid-right dot missing");
        assert!(ink(cx + 2, cy + 17), "bottom-left dot missing");
        assert!(ink(cx + 7, cy + 17), "bottom-right dot missing");
        // Dots 1+2 only (U+2803): left column, top two rows — the right
        // column of the cell stays untouched.
        let mut px2 = vec![0u8; px_size()];
        draw_braille(&mut px2, 0, 0, '\u{2803}', (255, 80, 80));
        assert!(px2[(2 * row_px as usize + 2) * 3] > 100, "dot 1 missing");
        for y in 0..BLOCK_H {
            for x in 5..BLOCK_W {
                let o = ((y * row_px + x) as usize) * 3;
                assert_eq!(px2[o], 0, "dot bleed into right column at ({x},{y})");
            }
        }
    }

    // --- Flagship demo regressions -----------------------------------------

    #[test]
    fn interference_document_renders_contours_and_sources() {
        // Small crop keeps this fast; the real export uses 142×35 cells.
        let mut app = interference_document(0.7);
        let px = render_plot_crop(&mut app, 60, 16);
        let inner = app.layout().plot_inner;
        assert_eq!(
            px.len(),
            u32::from(inner.width) as usize
                * BLOCK_W as usize
                * u32::from(inner.height) as usize
                * BLOCK_H as usize
                * 3
        );
        // The four contour colours and the gold sources must all appear.
        let targets = [
            CREST_CYAN,
            TROUGH_LAV,
            CREST_BRIGHT,
            TROUGH_VIOLET,
            EMITTER_GOLD,
        ];
        let mut hits = [0usize; 5];
        for chunk in px.chunks(3) {
            for (i, t) in targets.iter().enumerate() {
                let d = chunk[0].abs_diff(t.0) as u32
                    + chunk[1].abs_diff(t.1) as u32
                    + chunk[2].abs_diff(t.2) as u32;
                if d <= 12 {
                    hits[i] += 1;
                }
            }
        }
        assert!(
            hits[0] + hits[1] + hits[2] + hits[3] > 200,
            "contours must render, got {hits:?}"
        );
        assert!(hits[4] > 0, "gold source points must render");
    }

    #[test]
    fn interference_loop_closes_at_full_revolution() {
        // t = 0 and t = TAU differ only by float noise in the phase format.
        let mut a0 = interference_document(0.0);
        let mut a1 = interference_document(TAU);
        let p0 = render_plot_crop(&mut a0, 100, 26);
        let p1 = render_plot_crop(&mut a1, 100, 26);
        assert_eq!(p0.len(), p1.len());
        let diff: u64 = p0.iter().zip(&p1).map(|(a, b)| a.abs_diff(*b) as u64).sum();
        let mean = diff as f64 / p0.len() as f64;
        assert!(
            mean < 3.0,
            "loop must close seamlessly, mean channel diff {mean}"
        );
    }

    #[test]
    fn mandelbrot_state_mirrors_on_return_and_peak_zoom() {
        let (s0, z0) = mandelbrot_state(0);
        let (sm, zm) = mandelbrot_state(MANDELBROT_FORWARD);
        let (se, ze) = mandelbrot_state(MANDELBROT_FRAMES);
        assert!((z0 - 1.0).abs() < 1e-12);
        assert!((zm - MANDELBROT_MAX_ZOOM).abs() < 1e-6);
        assert!((ze - 1.0).abs() < 1e-12);
        assert_eq!(s0.width, se.width, "return leg must retrace the drift");
        assert_eq!(s0.center_im, se.center_im);
        assert_eq!(s0.iterations, se.iterations);
        assert!(
            sm.iterations > s0.iterations,
            "deep zoom needs more iterations"
        );
        assert!((s0.center_re - ZOOM_TARGET_RE).abs() < 1e-12);
    }

    #[test]
    fn mandelbrot_plot_has_structure_and_no_blank_rows() {
        // Frame 0: the full set, no supersampling — fast enough for a test.
        let plot = mandelbrot_plot(0);
        assert_eq!(plot.len(), (PLOT_W * PLOT_H * 3) as usize);
        let flat = plot.chunks(3).all(|c| c == &plot[0..3]);
        assert!(!flat, "the set must not be a flat colour");
        for row in [0u32, PLOT_H / 2, PLOT_H - 1] {
            let start = (row * PLOT_W * 3) as usize;
            let end = start + (PLOT_W * 3) as usize;
            let distinct: std::collections::HashSet<&[u8]> = plot[start..end].chunks(3).collect();
            assert!(distinct.len() >= 2, "row {row} is blank");
        }
    }

    #[test]
    fn deep_zoom_view_shows_boundary_detail() {
        // The deepest view must still resolve structure when rendered small.
        let (st, _) = mandelbrot_state(MANDELBROT_FORWARD);
        let img = fractal::render(&st, 300, 150, 1, None);
        assert_eq!(img.len(), 300 * 150 * 3);
        let distinct: std::collections::HashSet<&[u8]> = img.chunks(3).collect();
        assert!(distinct.len() > 8, "deep view must show gradient structure");
    }

    #[test]
    fn shell_text_composites_glyphs() {
        let mut shell = Shell::new(220, 60);
        let before = shell.px.clone();
        let w = shell.text_width(15, "Hi");
        assert!(w > 10);
        shell.text(10, 20, 15, "Hi", SHELL_TEXT);
        assert_ne!(shell.px, before, "text must leave ink");
        // Right-aligned text stays inside the canvas.
        shell.text_right(210, 40, 11, "p = 2t", SHELL_MUTED);
    }

    #[test]
    fn all_demos_registry_is_well_formed() {
        assert_eq!(ALL_DEMOS.len(), 5);
        let names: Vec<_> = ALL_DEMOS.iter().map(|d| d.name()).collect();
        assert_eq!(names[0], "mandelbrot");
        assert_eq!(names[1], "interference");
        for d in ALL_DEMOS {
            assert!(d.frames() >= 30);
            let (w, h) = d.frame_size();
            assert!(w > 0 && h > 0);
        }
        assert_eq!(ALL_DEMOS[0].frame_size(), (EXPORT_W, EXPORT_H));
        assert_eq!(ALL_DEMOS[2].frame_size(), (DEMO_ROW_PX, DEMO_IMG_H));
    }
}
