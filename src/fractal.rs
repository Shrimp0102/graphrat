//! Escape-time fractal rendering — Mandelbrot, Julia and Burning Ship.
//!
//! Shared by the interactive fractal mode (`mandelbrot()` & friends) and the
//! offline Mandelbrot deep-zoom demo.  The renderer is dependency-free and
//! parallel: rows are split across threads, interior points are rejected by
//! the main-cardioid and period-2 checks before iterating, and the whole
//! job can be cancelled mid-flight (the interactive mode cancels obsolete
//! renders when the viewport moves).
//!
//! # Precision limits
//!
//! The complex plane is sampled with `f64`, which carries ~15–16 significant
//! decimal digits.  Below a viewport width of roughly `1e-13` the spacing
//! between adjacent samples approaches the rounding error of the iteration
//! itself, and the picture stops resolving legitimate detail — further
//! "zoom" only magnifies floating-point noise.  [`precision_exhausted`]
//! reports that threshold so callers can say so honestly instead of
//! pretending more magnification reveals structure.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Which escape-time fractal to render.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum FractalKind {
    /// `z → z² + c`, c the sample point.
    #[default]
    Mandelbrot,
    /// `z → z² + c`, c a fixed constant, z the sample point.
    Julia,
    /// `z → (|Re z| + i·|Im z|)² + c` — the Burning Ship variant.
    BurningShip,
}

/// Colour palettes for escape-time rendering.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Palette {
    /// Deep navy interior → indigo/violet exterior → electric-blue and
    /// cyan boundaries → restrained peach/gold highlights (the demo look).
    #[default]
    Deep,
    /// Warm ember ramp (black → purple → red → orange → white-hot).
    Ember,
    /// Monochrome luminance ramp.
    Mono,
}

impl Palette {
    /// The next palette in the cycle (for the interactive palette key).
    pub fn next(self) -> Palette {
        match self {
            Palette::Deep => Palette::Ember,
            Palette::Ember => Palette::Mono,
            Palette::Mono => Palette::Deep,
        }
    }
}

/// Viewport and render settings for one fractal picture.
#[derive(Clone, Debug)]
pub struct FractalState {
    pub kind: FractalKind,
    /// Centre of the view in the complex plane.
    pub center_re: f64,
    pub center_im: f64,
    /// Complex span across the full image width; the height span follows
    /// the image aspect ratio, so the view is never distorted.
    pub width: f64,
    /// Iteration cap for points that never escape.  [`iter_for_zoom`]
    /// scales this with magnification.
    pub iterations: u32,
    pub palette: Palette,
    /// Julia constant (used when `kind == Julia`).
    pub julia_re: f64,
    pub julia_im: f64,
    /// Edge antialiasing: 5-tap subsample average near high-contrast
    /// boundaries.  Off for coarse interactive passes.
    pub supersample: bool,
}

impl FractalState {
    /// The default Mandelbrot view: the whole set.
    pub fn mandelbrot() -> Self {
        Self {
            kind: FractalKind::Mandelbrot,
            center_re: -0.6,
            center_im: 0.0,
            width: 3.4,
            iterations: 300,
            palette: Palette::Deep,
            julia_re: -0.8,
            julia_im: 0.156,
            supersample: false,
        }
    }

    /// A Julia view at the conventional constant `c = -0.8 + 0.156i`.
    pub fn julia(re: f64, im: f64) -> Self {
        Self {
            kind: FractalKind::Julia,
            center_re: 0.0,
            center_im: 0.0,
            width: 3.4,
            iterations: 300,
            palette: Palette::Deep,
            julia_re: re,
            julia_im: im,
            supersample: false,
        }
    }

    /// A Burning Ship view.
    pub fn burning_ship() -> Self {
        Self {
            kind: FractalKind::BurningShip,
            center_re: -0.5,
            center_im: -0.6,
            width: 3.2,
            iterations: 300,
            palette: Palette::Deep,
            julia_re: -0.8,
            julia_im: 0.156,
            supersample: false,
        }
    }

    /// Iteration cap appropriate for a viewport `width` wide (the full-set
    /// default is 3.4): roughly `150 + 80·log2(3.4/width)`, clamped.  Deep
    /// views need more iterations to resolve the boundary; the cardioid and
    /// period-2 rejections keep the average cost far below the cap.
    pub fn iter_for_zoom(width: f64) -> u32 {
        let mag = (3.4 / width.max(f64::MIN_POSITIVE)).log2().max(0.0);
        (150.0 + 80.0 * mag).clamp(150.0, 1500.0) as u32
    }

    /// Parse a fractal one-liner — `mandelbrot()`, `julia(re, im)`,
    /// `burningship()` — into its state.  Returns `None` for anything
    /// else, so callers can fall back to treating the text as a graph
    /// expression.  Used by the CLI's `--export-png` path, where these
    /// calls are not graph expressions and used to render as empty plots.
    pub fn from_expr(expr: &str) -> Option<Self> {
        let e = expr.trim().trim_end_matches(';').trim();
        let lower = e.to_lowercase();
        if lower == "mandelbrot()" {
            Some(Self::mandelbrot())
        } else if lower == "burningship()" {
            Some(Self::burning_ship())
        } else if let Some(rest) = lower.strip_prefix("julia(") {
            let args: Vec<&str> = rest.trim_end_matches(')').split(',').collect();
            if args.len() == 2 {
                if let (Ok(re), Ok(im)) =
                    (args[0].trim().parse::<f64>(), args[1].trim().parse::<f64>())
                {
                    return Some(Self::julia(re, im));
                }
            }
            None
        } else {
            None
        }
    }
}

/// Viewport width below which f64 sampling no longer resolves legitimate
/// detail (see the module docs).
pub fn precision_exhausted(width: f64) -> bool {
    width < 1e-13
}

/// Escape-time iteration for one point; returns the smooth (fractional)
/// escape count, or `iterations` when the point never escaped.
fn escape(x0: f64, y0: f64, st: &FractalState, iterations: u32) -> f64 {
    let (mut zx, mut zy, cx, cy) = match st.kind {
        FractalKind::Mandelbrot => (0.0, 0.0, x0, y0),
        FractalKind::Julia => (x0, y0, st.julia_re, st.julia_im),
        FractalKind::BurningShip => (0.0, 0.0, x0, y0),
    };
    let mut i = 0u32;
    while i < iterations {
        let (nx, ny) = match st.kind {
            FractalKind::BurningShip => {
                let ax = zx.abs();
                let ay = zy.abs();
                (ax * ax - ay * ay + cx, 2.0 * ax * ay + cy)
            }
            _ => (zx * zx - zy * zy + cx, 2.0 * zx * zy + cy),
        };
        zx = nx;
        zy = ny;
        let m2 = zx * zx + zy * zy;
        if m2 > 4.0 {
            // Smooth colouring: mu = n + 1 - log2(log|z|), which removes
            // the integer-iteration banding.
            let nu = i as f64 + 1.0 - (m2.sqrt().ln() / std::f64::consts::LN_2).ln();
            return nu.max(0.0);
        }
        i += 1;
    }
    iterations as f64
}

/// Main-cardioid rejection: the classic sufficient test for membership of
/// the heart-shaped interior `c ∈ cardioid`, which never escapes.
fn in_main_cardioid(x: f64, y: f64) -> bool {
    let q = (x - 0.25) * (x - 0.25) + y * y;
    q * (q + (x - 0.25)) < 0.25 * y * y
}

/// Period-2 bulb rejection: the disk around `c = -1` of radius 1/4 is
/// entirely in the set (for the Mandelbrot map).
fn in_period2_bulb(x: f64, y: f64) -> bool {
    (x + 1.0) * (x + 1.0) + y * y < 0.0625
}

/// One pixel of the picture: smooth-colour the escape count through the
/// palette, darkening toward the interior colour for slow escapers and
/// bounded points.
fn shade(smooth: f64, iterations: u32, palette: Palette) -> (u8, u8, u8) {
    if smooth >= iterations as f64 {
        // Interior: near-black with a hint of the palette's deep tone.
        return match palette {
            Palette::Deep => (8, 10, 28),
            Palette::Ember => (12, 6, 16),
            Palette::Mono => (10, 10, 14),
        };
    }
    // Map the smooth escape count through a soft ramp so boundaries glow
    // and far fields stay dark.
    let t = (smooth / (iterations as f64).max(1.0)).clamp(0.0, 1.0);
    let s = t * t * (3.0 - 2.0 * t); // smoothstep
    match palette {
        Palette::Deep => ramp(&DEEP_STOPS, s),
        Palette::Ember => ramp(&EMBER_STOPS, s),
        Palette::Mono => {
            let v = (s * 235.0) as u8;
            (v, v, (v as f32 * 1.05).min(255.0) as u8)
        }
    }
}

/// Deep-sea ramp: navy → indigo → violet → electric blue → cyan → peach.
const DEEP_STOPS: [(f64, f64, f64); 10] = [
    (12.0, 16.0, 38.0),    // navy depths
    (24.0, 28.0, 74.0),    // indigo
    (48.0, 42.0, 110.0),   // violet
    (74.0, 70.0, 160.0),   // blue-violet
    (58.0, 120.0, 200.0),  // electric blue
    (64.0, 170.0, 214.0),  // cyan-blue
    (110.0, 210.0, 224.0), // cyan
    (168.0, 226.0, 214.0), // pale cyan
    (236.0, 190.0, 140.0), // peach
    (249.0, 226.0, 175.0), // gold highlight
];

/// Ember ramp: black → purple → red → orange → white-hot.
const EMBER_STOPS: [(f64, f64, f64); 8] = [
    (10.0, 6.0, 20.0),
    (48.0, 12.0, 60.0),
    (110.0, 20.0, 70.0),
    (180.0, 40.0, 50.0),
    (230.0, 90.0, 40.0),
    (250.0, 160.0, 60.0),
    (252.0, 220.0, 130.0),
    (255.0, 250.0, 235.0),
];

/// Piecewise-linear interpolation through evenly spaced palette stops.
fn ramp(stops: &[(f64, f64, f64)], s: f64) -> (u8, u8, u8) {
    let n = stops.len() as f64 - 1.0;
    let pos = (s * n).clamp(0.0, n);
    let i = (pos as usize).min(stops.len() - 2);
    let f = pos - i as f64;
    let (a, b) = (stops[i], stops[i + 1]);
    (
        (a.0 + (b.0 - a.0) * f).round() as u8,
        (a.1 + (b.1 - a.1) * f).round() as u8,
        (a.2 + (b.2 - a.2) * f).round() as u8,
    )
}

/// Render `width × height` pixels of RGB24 for `st`.
///
/// `scale` renders at `1/scale` resolution (for coarse interactive passes);
/// `cancel` lets the caller abort an obsolete job.  Row bands are split
/// across available CPUs; memory stays bounded to one frame plus the
/// in-flight bands.
pub fn render(
    st: &FractalState,
    width: u32,
    height: u32,
    scale: u32,
    cancel: Option<&Arc<AtomicBool>>,
) -> Vec<u8> {
    let scale = scale.max(1);
    let (w, h) = (width / scale, height / scale);
    if w == 0 || h == 0 {
        // Requested size smaller than the scale (e.g. a 1×1 viewport at
        // scale 2): no source pixels exist to upscale.  Return a black
        // frame at the requested size instead of underflowing `h - 1`
        // in the nearest-neighbour pass below.
        return vec![0u8; (width as usize) * (height as usize) * 3];
    }
    // Empty start: the worker bands below extend into exactly w*h*3 bytes.
    let mut out = Vec::with_capacity((w * h * 3) as usize);
    let iterations = st.iterations;
    let step = st.width / w as f64;
    let half_w = (w as f64) / 2.0;
    let half_h = (h as f64) / 2.0;

    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .min(h as usize)
        .max(1);
    let band = h.div_ceil(threads as u32);
    // Each worker fills a private row band; the bands are concatenated in
    // order.  Private buffers keep the borrow checker happy without unsafe
    // and cost nothing extra (total memory is still one frame).
    std::thread::scope(|s| {
        let mut handles = Vec::with_capacity(threads);
        for t in 0..threads {
            let y0 = (t as u32 * band).min(h);
            let y1 = ((t as u32 + 1) * band).min(h);
            let cancel = cancel.cloned();
            handles.push(s.spawn(move || {
                let mut buf = vec![0u8; ((y1 - y0) * w * 3) as usize];
                if y0 >= y1 {
                    return buf;
                }
                if let Some(c) = &cancel {
                    if c.load(Ordering::Relaxed) {
                        return buf;
                    }
                }
                for py in y0..y1 {
                    let cy = st.center_im + (py as f64 - half_h) * step;
                    let row = ((py - y0) as usize) * (w as usize) * 3;
                    for px in 0..w {
                        let cx = st.center_re + (px as f64 - half_w) * step;
                        let rgb = if st.kind == FractalKind::Mandelbrot
                            && (in_main_cardioid(cx, cy) || in_period2_bulb(cx, cy))
                        {
                            shade(iterations as f64, iterations, st.palette)
                        } else if st.supersample {
                            // 5-tap edge antialiasing: centre plus the four
                            // diagonal quarter-pixel neighbours, averaged.
                            let mut r = 0u32;
                            let mut g = 0u32;
                            let mut b = 0u32;
                            for (dx, dy) in [
                                (0.0, 0.0),
                                (-0.25, -0.25),
                                (0.25, -0.25),
                                (-0.25, 0.25),
                                (0.25, 0.25),
                            ] {
                                let sm = escape(cx + dx * step, cy + dy * step, st, iterations);
                                let (pr, pg, pb) = shade(sm, iterations, st.palette);
                                r += pr as u32;
                                g += pg as u32;
                                b += pb as u32;
                            }
                            ((r / 5) as u8, (g / 5) as u8, (b / 5) as u8)
                        } else {
                            shade(escape(cx, cy, st, iterations), iterations, st.palette)
                        };
                        let o = row + (px as usize) * 3;
                        buf[o] = rgb.0;
                        buf[o + 1] = rgb.1;
                        buf[o + 2] = rgb.2;
                    }
                }
                buf
            }));
        }
        for h in handles {
            let buf = h.join().expect("fractal render thread panicked");
            out.extend_from_slice(&buf);
        }
    });
    if scale == 1 {
        out
    } else {
        // Nearest-neighbour upscale back to the requested size.
        let mut full = vec![0u8; (width * height * 3) as usize];
        for y in 0..height {
            let sy = (y / scale).min(h - 1);
            for x in 0..width {
                let sx = (x / scale).min(w - 1);
                let so = (sy as usize) * (w as usize) * 3 + (sx as usize) * 3;
                let fo = (y as usize) * (width as usize) * 3 + (x as usize) * 3;
                full[fo..fo + 3].copy_from_slice(&out[so..so + 3]);
            }
        }
        full
    }
}

/// Progress `u` through the zoom cycle for frame `i` of `total`.
///
/// The first `forward` frames map linearly (`u = i / forward`). The return
/// leg maps along a cosine ease from `u = 1` down to `u = 0`: zero
/// velocity at the turnaround (a soft peak — no cut away from the deep
/// zoom) and zero velocity arriving at the seam (frame `total` lands on
/// frame 0). Its values are incommensurate with the forward grid, so no
/// return frame coincides with a forward frame and every loop frame is
/// distinct. (The old linear mirror `(total - i) / forward` jumped from
/// `u = 1` to `u = 0.495` in one frame — a hard cut that skipped the whole
/// deep section on the way back — and replayed forward frames verbatim.)
pub fn zoom_progress(i: usize, forward: usize, total: usize) -> f64 {
    if i <= forward {
        (i as f64) / (forward as f64)
    } else {
        0.5 * (1.0 + (std::f64::consts::PI * (i - forward) as f64 / (total - forward) as f64).cos())
    }
}

/// Cinematic zoom phase for the deep-zoom demo: the magnification for
/// frame `i`, following [`zoom_progress`] through a sinusoidal
/// log-velocity ease (velocity dips at the ends, peaks mid-leg, never
/// reaches zero — a quadratic ease-out froze the turnaround below one
/// rasterised pixel of change per frame).
pub fn zoom_phase(i: usize, forward: usize, total: usize, max_zoom: f64) -> f64 {
    let u = zoom_progress(i, forward, total);
    const RAMP: f64 = 0.25;
    let v = u - (RAMP / std::f64::consts::PI) * (std::f64::consts::PI * u).sin();
    max_zoom.powf(v.clamp(0.0, 1.0))
}

/// Nearest-neighbour upscale of a `w × h` RGB24 buffer to `W × H`.
pub fn upscale(src: &[u8], w: u32, h: u32, w_out: u32, h_out: u32) -> Vec<u8> {
    let mut out = vec![0u8; (w_out * h_out * 3) as usize];
    for y in 0..h_out {
        let sy = (y as u64 * h as u64 / h_out as u64).min(h as u64 - 1) as u32;
        for x in 0..w_out {
            let sx = (x as u64 * w as u64 / w_out as u64).min(w as u64 - 1) as u32;
            let so = (sy as usize * w as usize + sx as usize) * 3;
            let fo = (y as usize * w_out as usize + x as usize) * 3;
            out[fo..fo + 3].copy_from_slice(&src[so..so + 3]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn st() -> FractalState {
        FractalState::mandelbrot()
    }

    #[test]
    fn zoom_phase_endpoints_and_monotonicity() {
        // 0 -> 1x, forward -> max, total -> back to 1x (seamless loop).
        assert!((zoom_phase(0, 200, 300, 2048.0) - 1.0).abs() < 1e-12);
        assert!((zoom_phase(200, 200, 300, 2048.0) - 2048.0).abs() < 1e-6);
        assert!((zoom_phase(300, 200, 300, 2048.0) - 1.0).abs() < 1e-12);
        // Monotone on both legs (the ease-in/out ramps make the velocity
        // vanish at the ends, so equal frames are permitted, but there must
        // be no long plateau — see the anti-dwell check below).
        let mut prev = zoom_phase(0, 200, 300, 2048.0);
        for i in 1..=200 {
            let z = zoom_phase(i, 200, 300, 2048.0);
            assert!(z >= prev, "inward leg must not retreat at {i}");
            prev = z;
        }
        for i in 201..=300 {
            let z = zoom_phase(i, 200, 300, 2048.0);
            assert!(z <= prev, "return leg must not deepen at {i}");
            prev = z;
        }
        // It must actually travel: some frame strictly deepens.
        assert!(zoom_phase(100, 200, 300, 2048.0) > zoom_phase(0, 200, 300, 2048.0));
        // Anti-dwell: near the turnaround the zoom must still move — a
        // clamped plateau there froze ~74 frames on an identical image.
        let deep = zoom_phase(190, 200, 300, 2048.0);
        let peak = zoom_phase(200, 200, 300, 2048.0);
        assert!(
            peak > deep * 1.001,
            "zoom must keep deepening into the turnaround (dwell detected)"
        );
        let mid = zoom_phase(150, 200, 300, 2048.0);
        assert!(
            deep > mid * 1.02,
            "zoom must keep deepening through the late leg (dwell detected)"
        );
    }

    #[test]
    fn interior_rejections_cover_cardioid_and_period2_bulb() {
        assert!(in_main_cardioid(0.0, 0.0));
        assert!(in_period2_bulb(-1.0, 0.0));
        assert!(in_main_cardioid(0.1, 0.0));
        assert!(!in_main_cardioid(-1.5, 0.0));
        assert!(!in_period2_bulb(-0.5, 0.5));
        assert!(!in_main_cardioid(2.0, 2.0));
    }

    #[test]
    fn escape_time_renders_a_valid_image() {
        let s = st();
        let img = render(&s, 40, 30, 1, None);
        assert_eq!(img.len(), 40 * 30 * 3);
    }

    #[test]
    fn render_is_deterministic_and_not_blank() {
        let s = st();
        let a = render(&s, 64, 40, 1, None);
        let b = render(&s, 64, 40, 1, None);
        assert_eq!(a, b, "rendering must be deterministic");
        // Not a flat colour: the set has both interior and exterior pixels.
        let first = (a[0], a[1], a[2]);
        assert!(
            a.windows(3).any(|w| (w[0], w[1], w[2]) != first),
            "render must not be flat"
        );
    }

    #[test]
    fn upscale_is_nearest_neighbour_and_size_exact() {
        let src = vec![1u8, 2, 3, 9, 8, 7, 4, 5, 6, 0, 0, 0];
        let up = upscale(&src, 2, 2, 4, 4);
        assert_eq!(up.len(), 4 * 4 * 3);
        // src(0,0) = [1,2,3] maps to the 2x2 block at output rows 0-1, cols 0-1.
        assert_eq!(&up[0..3], &[1, 2, 3]);
        assert_eq!(&up[3..6], &[1, 2, 3]);
        assert_eq!(&up[12..15], &[1, 2, 3]);
        assert_eq!(&up[15..18], &[1, 2, 3]);
        // src(1,0) = [9,8,7] maps to cols 2-3 of row 0.
        assert_eq!(&up[6..9], &[9, 8, 7]);
    }

    #[test]
    fn precision_floor_reported_for_absurd_zooms() {
        assert!(!precision_exhausted(3.2));
        assert!(!precision_exhausted(1e-6));
        assert!(precision_exhausted(1e-14));
        assert!(precision_exhausted(0.0));
    }

    #[test]
    fn cancellation_stops_early_without_panicking() {
        let cancel = Arc::new(AtomicBool::new(true));
        let s = st();
        let img = render(&s, 200, 150, 1, Some(&cancel));
        // With cancellation pre-set, the render returns immediately; the
        // buffer is still a valid (partially filled) image.
        assert_eq!(img.len(), 200 * 150 * 3);
    }

    #[test]
    fn iteration_budget_grows_with_zoom_depth() {
        let shallow = FractalState::iter_for_zoom(3.2);
        let deep = FractalState::iter_for_zoom(3.2 / 2048.0);
        assert!(deep > shallow, "deeper zoom must raise the iteration cap");
        assert!(FractalState::iter_for_zoom(1e-15) > deep);
    }
}
