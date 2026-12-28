//! Animated demo scenes for the README GIFs.
//!
//! Three scenes rendered frame-by-frame by `examples/animate.rs`:
//!
//! - **cube** — the 12 edges of a cube as parametric curves, rotated about
//!   the y axis by slider `a` and tilted about x by a fixed angle. The
//!   document is slider-driven, so it also animates live in the TUI (space).
//! - **accretion-disk** — concentric point-list rings in Keplerian
//!   differential rotation. Point lists take numeric literals only, so the
//!   phase is baked into the coordinates per frame. Point counts and phase
//!   rates are quantised so every ring maps onto itself after one loop:
//!   the GIF closes exactly.
//! - **harmonograph** — two coupled damped pendulums per axis; slider `p`
//!   drifts the phase of the second term on each axis (integer rates, so
//!   the loop closes exactly too). Slider-driven, animates live in the TUI.
//!
//! Frame counts and delays live here so the example, the tests, and the
//! README agree. GIF *encoding* deliberately lives in the example, not
//! here: the `image` crate's gif feature is a dev-dependency and must not
//! leak into the shipped binary.

use ratatui::{backend::TestBackend, buffer::Cell, style::Color, Terminal};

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
const BLOCK_W: u32 = 8;
const BLOCK_H: u32 = 16;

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

/// Add one point-list ring at radius `r`: `n` dots at angles
/// `2πi/n + phase·j/n`, phase baked in as numeric literals (point lists
/// reject expressions). With `j` an integer every ring maps onto itself
/// after `phase` advances by 2π, so the loop closes exactly.
fn add_disk_ring(app: &mut App, r: f64, n: usize, j: usize, phase: f64, color: (u8, u8, u8)) {
    let mut pts = String::from("[");
    for i in 0..n {
        if i > 0 {
            pts.push_str(", ");
        }
        let th = (TAU * i as f64 / n as f64 + phase * j as f64 / n as f64) % TAU;
        pts.push_str(&format!("({:.4}*cos({th:.5}), {:.4}*sin({th:.5}))", r, r));
    }
    pts.push(']');
    app.add_expression(&pts).expect("disk ring parses");
    let idx = app.curves.len() - 1;
    app.curves[idx].color = Color::Rgb(color.0, color.1, color.2);
}

/// Document for the accretion-disk scene at phase `phase` (radians): a
/// bright photon ring plus seven heat-ramped bands, each two concentric
/// rings in Keplerian differential rotation. Rebuild per frame — point
/// lists bake their coordinates.
pub fn accretion_disk_document(phase: f64) -> App {
    let mut app = App::default();
    app.delete_last();
    app.equal_aspect = true;
    // x span chosen so the vertical extent (the binding constraint at
    // 24 rows) just fits the outermost ring — maximises on-screen disc.
    app.viewport.x_min = -4.45;
    app.viewport.x_max = 4.45;

    const R_IN: f64 = 0.35;
    const R_OUT: f64 = 2.2;
    const BANDS: usize = 7;
    const N_INNER: f64 = 96.0; // dots on the innermost band ring
    const J_INNER: f64 = 64.0; // phase quanta of the innermost ring

    // Photon ring: thin, white, fastest.
    add_disk_ring(&mut app, 0.30, 96, 60, phase, DISK_HEAT[0]);

    for (k, &heat) in DISK_HEAT.iter().enumerate().take(BANDS) {
        let frac = k as f64 / (BANDS as f64 - 1.0);
        let r = R_IN * (R_OUT / R_IN).powf(frac);
        // Dot count scales with radius (capped) so linear density stays
        // roughly even; the phase quantum follows Kepler's r^-3/2 law.
        let n = (N_INNER * r / R_IN).round().clamp(48.0, 240.0) as usize;
        let j = (J_INNER * (R_IN / r).powf(1.5)).round().max(3.0) as usize;
        // Two concentric rings per band give the disc radial thickness;
        // each keeps n-fold symmetry, so the loop still closes exactly.
        add_disk_ring(&mut app, r * 0.955, n, j, phase, heat);
        add_disk_ring(&mut app, r * 1.045, n, j, phase, heat);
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
        blurb: "black-hole accretion disk — Keplerian differential rotation, exact loop",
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

/// Rasterised frame size in bytes: `DEMO_WIDTH*8 × DEMO_HEIGHT*16` pixels,
/// three bytes each.
pub fn px_size() -> usize {
    (u32::from(DEMO_WIDTH) * BLOCK_W * u32::from(DEMO_HEIGHT) * BLOCK_H * 3) as usize
}

/// Render `app` headlessly and rasterise the buffer to RGB pixels: each
/// cell becomes an 8×16 block coloured by its glyph's foreground (canvas
/// background for blank cells). Returns [`px_size`] bytes.
pub fn frame_to_rgb(app: &mut App) -> Vec<u8> {
    let mut term = Terminal::new(TestBackend::new(DEMO_WIDTH, DEMO_HEIGHT)).expect("backend");
    term.draw(|f| crate::render(app, f)).expect("draw");
    let buf = term.backend().buffer().clone();
    let mut px = vec![0u8; px_size()];
    for y in 0..DEMO_HEIGHT {
        for x in 0..DEMO_WIDTH {
            let (r, g, b) = cell_rgb(&buf[(x, y)]);
            for dy in 0..BLOCK_H {
                let row = ((y as u32 * BLOCK_H + dy) * u32::from(DEMO_WIDTH) * BLOCK_W) as usize;
                for dx in 0..BLOCK_W {
                    let off = (row + (x as u32 * BLOCK_W + dx) as usize) * 3;
                    px[off] = r;
                    px[off + 1] = g;
                    px[off + 2] = b;
                }
            }
        }
    }
    px
}

/// Colour of one cell as RGB: drawn glyphs take their foreground, blank
/// cells the canvas background. Reset colours fall back to the theme
/// constants; the named ANSI colours get Catppuccin values.
fn cell_rgb(cell: &Cell) -> (u8, u8, u8) {
    let sym = cell.symbol();
    let blank = sym.is_empty() || sym == " ";
    let color = if blank { cell.bg } else { cell.fg };
    if matches!(color, Color::Reset) {
        return if blank {
            rgb_of(CANVAS_BG)
        } else {
            rgb_of(TEXT_COLOR)
        };
    }
    rgb_of(color)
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
        assert_eq!(app.curves.len(), 15, "photon ring + 7 bands × 2 rings");
        let syms = plot_symbols(&render_frame(&mut (scene.build)(0)));
        let dots = syms.iter().filter(|s| *s == "●").count();
        // ~2500 points total; even after cell collisions the plot should
        // show a dense scatter.
        assert!(dots > 300, "disk too sparse: {dots} dots");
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
        // Pin the block layout: every pixel of every 8x16 block must equal
        // its cell's colour. A stride/indexing bug (the v0.18.0 rasteriser
        // wrote at pixel_offset + 3*px instead of (pixel_offset + px) * 3)
        // bleeds neighbouring cells into blocks and leaves whole regions of
        // the image untouched, so this fails on exactly that regression.
        let mut term = Terminal::new(TestBackend::new(DEMO_WIDTH, DEMO_HEIGHT)).expect("backend");
        term.draw(|f| crate::render(&mut app, f)).expect("draw");
        let buf = term.backend().buffer().clone();
        let row_px = u32::from(DEMO_WIDTH) * BLOCK_W;
        for y in 0..DEMO_HEIGHT {
            for x in 0..DEMO_WIDTH {
                let (r, g, b) = cell_rgb(&buf[(x, y)]);
                for dy in 0..BLOCK_H {
                    let row = ((y as u32 * BLOCK_H + dy) * row_px) as usize;
                    for dx in 0..BLOCK_W {
                        let off = (row + (x as u32 * BLOCK_W + dx) as usize) * 3;
                        assert_eq!(
                            &px[off..off + 3],
                            &[r, g, b],
                            "block ({x},{y}) pixel ({dx},{dy})"
                        );
                    }
                }
            }
        }
        // Not a flat image: the wireframe paints cells unlike the canvas.
        let mut distinct = std::collections::HashSet::new();
        for chunk in px.chunks(3) {
            distinct.insert([chunk[0], chunk[1], chunk[2]]);
            if distinct.len() > 8 {
                break;
            }
        }
        assert!(distinct.len() > 2, "frame looks flat");
    }
}
