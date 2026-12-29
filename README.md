# graphrat

A graphing calculator for your terminal. Enter equations on the left and watch the graph change on the right.

## Build and run

### 1. Install Rust once

Rust includes **Cargo**, which downloads and builds Graphrat for you. If `cargo --version` already works, skip to step 2.

| Your system | How to get ready |
| --- | --- |
| Windows | Run the [Rust installer](https://rust-lang.org/tools/install/). Choose the defaults and install the Visual Studio C++ build tools if prompted. Open **PowerShell** from Start. |
| macOS | Open **Terminal** using Spotlight. Run `xcode-select --install` and finish the installer if it opens. Then [install Rust](https://rust-lang.org/tools/install/). |
| Ubuntu or Debian | Open **Terminal**. Run `sudo apt update` followed by `sudo apt install build-essential curl`. Then [install Rust](https://rust-lang.org/tools/install/). |
| Other Linux | Install GCC or Clang with your package manager, then [install Rust](https://rust-lang.org/tools/install/). |

Reopen your terminal and run `cargo --version`. A version number means you're ready.

### 2. Build Graphrat

Paste this command into PowerShell or Terminal and press Enter. It builds the latest code on `main` from any folder. If you downloaded a ZIP, [use your local copy instead](#build-from-a-zip-or-local-copy).

```sh
cargo install --locked --git https://github.com/Shrimp0102/graphrat
```

The first build needs an internet connection and can take a few minutes. Wait for `Installed package` and the command prompt to return.

### 3. Start graphing

```sh
graphrat
```

You should see **sin(x)** on the left and a wave on the right.

1. Press `i`, type `a*x+b`, then press **Enter** and **Esc**. A straight line appears.
2. Drag the `b` slider left or right, or press `.` then `]` to move the line up.
3. Press `h` for help, **Esc** to close it and `q` to quit.

**Next time, just type `graphrat`.** To open with your own curves, try `graphrat "x^2" "sin(x)"`.

### Build from a ZIP or local copy

Once Rust is installed, you can run a downloaded copy or a branch with local changes.

1. If you need a copy, choose the branch you want on GitHub, then **Code → Download ZIP**. Extract the ZIP using **Extract All** on Windows or your usual archive tool.
2. Find the folder containing **Cargo.toml** and **src**. In the terminal, type `cd` followed by a space, drag that folder into the terminal and press Enter.
3. Run the following command in that folder each time you want to start Graphrat.

```sh
cargo run --locked
```

To supply your own equations, use `cargo run --locked -- "x^2" "sin(x)"`. To install this copy for use from any folder, run `cargo install --locked --path .` once.

<details>
<summary>Having trouble starting?</summary>

| What you see | What to try |
| --- | --- |
| `cargo` or `graphrat` isn't recognized | Reopen your terminal. Check `cargo --version` and confirm step 2 finished successfully. |
| Missing linker, `cc` or `link.exe` | Install the build tools for your system in step 1, then retry the build. |
| `could not find Cargo.toml` | Run `dir` in PowerShell or `ls` on macOS/Linux. Open the extracted folder that lists `Cargo.toml`. |
| Shortcuts type letters into the editor | Press Esc to finish editing, then try the shortcut again. Ctrl+C exits from any mode. |

</details>

[Controls](#keys-and-mouse) · [Example equations](#curve-types) · [Demos](#demos)

## Features

- **Expression parser** — Pratt parser with `+ - * / ^`, implicit
  multiplication (`2x`, `3(x+1)`), 29 functions (trig, hyperbolic, inverse,
  `exp ln log sqrt abs floor ceil sign min max`), number theory
  (`mod gcd lcm nCk nPk nthroot atan2 hypot`), list statistics (`mean
  median stdev sum prod` over `[...]`), constants (`pi e tau`, φ), `|x|`
  bars, `sin⁻¹` syntax, and Unicode input (`√ ∫ ∑ ∏ ≤ ≥ ≠`, full Greek).
- **Curve kinds** — explicit, points, polar, parametric, implicit
  (marching squares), inequalities (shaded regions), `{...}` domain
  restrictions (piecewise ranges, holes), data lists with least-squares
  regression, and isometric 3D surfaces `z = f(x, y)`. See
  [Curve types](#curve-types).
- **Calculus** — `sum(k=1..100, k)`, `int(sin(x), x, 0, pi)` (composite
  Simpson with Richardson refinement and an aliasing-resistant
  cross-check), `d/dx (x^3-3x)` or postfix `(x^3-3x)'`. `Tab` expands
  `sum`/`prod`/`int` into Desmos-style slot templates; constant results
  show their answer inline (`∫₀² x² dx = 2.667`) instead of plotting.
- **Definitions & sliders** — `a = 3` and `g(x) = x^2` are reusable
  everywhere, re-resolve live, and nest safely (circular definitions error
  out); `a = 2 [0, 6.283, 0.1]` seeds a bounded slider. `[` `]` nudge,
  `,` `.` switch parameters, `a` toggles animation.
- **Analysis** — roots ◇, intersections ◆, and extrema ▴/▾ are marked
  automatically; mouse hover traces the nearest point and reads `(x, y)`.
- **Visual math** — the sidebar typesets expressions the way they look on
  paper: stacked fractions, `∫₀¹ x² dx`, superscripts/subscripts/radicals,
  Greek letters — each row in its curve's color.
- **Sessions & export** — `s`/`o` save and reload the whole workspace; `x`
  exports the last data list to CSV; `p`/`P` export the view as PNG/SVG
  (the SVG is vector, with tick labels and a legend).
- **Rendering** — braille-smooth curves (2×4 sub-cell resolution) with
  asymptote breaks so `1/x` and `tan(x)` don't draw connector lines;
  layered Catppuccin Mocha dark theme, transparent by default;
  colorblind-safe palette on `c`; responsive from a 40-col pane to a
  200-col window.
- **Quality of life** — undo/redo, macro record/replay (`r`/`Shift+R`),
  live ghost preview while typing, searchable function library (`l`),
  modal help (`h`), input history, caret editing.

## Curve types

| Form | Example | Notes |
|---|---|---|
| explicit | `x^2`, `y = sin(x)` | sampled along the visible x range; `y =` is optional |
| point | `(2, 3)`, `(pi, e)` | labeled `●` marker; hover snaps to it |
| polar | `r = cos(2theta)` | `theta` in `[-4pi, 4pi]`; roses, cardioids, lemniscates |
| parametric | `(cos(t), sin(t))` | `t` in `[-4pi, 4pi]`; circles, spirals, Lissajous |
| implicit | `x^2+y^2=1`, `y = x^3-x` | F = lhs − rhs = 0 via marching squares; any two-variable equation |
| inequality | `y > x^2`, `y <= sin(x)` | region shaded `░`, boundary dashed for strict `<`/`>` |
| restriction | `x^2 {x >= 0}`, `(x^2-4)/(x-2) {x != 2}` | trailing `{...}` on any form; piecewise ranges and holes too |
| data list | `[1, 2, 7, 10]` | ● points at x = 1..n; numeric entries only |
| point list | `[(1, 2), (3, 4)]` | static scatter dots — paste CSV-style pairs |
| surface | `z = x^2 + y^2` | isometric 3D wireframe — pan/zoom re-domain the x/y grid |
| regression | `y~mx+b`, `y~a*b^x`, `y~a*x^b`, `y~a+b*ln(x)` | least-squares fit of the last visible list; polynomial/log/logistic solved, exp/power by Nelder-Mead |
| slider | `y=ax^2`, `a*x+b`, `a = 2 [0, 6.283, 0.1]` | any single letter but `x`/`y`; `[` `]` adjust by the param's step, `,` `.` switch |
| definition | `a = 3`, `g(x) = x^2`, `a = 2 [0, 10, 0.5]` | single-letter name (or Greek); reusable everywhere, re-resolves live; `[min, max, step]` seeds a bounded slider |

Variables are scoped per form: `theta` only in polar right-hand sides, `t`
only in parametric components, tuple points take constants. In explicit and
implicit forms, single letters that aren't `x` or `y` are slider parameters.
`pi` and `e` work everywhere; whole-word `pi`/`theta` display as π/θ
(pasting the symbols works too).

## Demos

Five headless scenes rendered through the real graphrat pipeline and
exported with the `animate` example — the GIF codec lives in a
dev-dependency, so the shipped binary stays codec-free. Every loop
closes exactly: the final frame is the first.

### Flagship exports

The two showpieces render at 1440×810 — a composited shell (title,
formula, legend, indicators) around a 1420×700 plot region. The GIFs
below are half-resolution previews; full-resolution exports are
generated on demand (commands below).

![Mandelbrot deep zoom](demos/mandelbrot-preview.gif)

**mandelbrot** — a 300-frame descent into Seahorse Valley from 1× to
2,048×: escape-time rendering with smooth iteration coloring, a
cosine-eased zoom cycle that turns around softly at maximum depth and
loops seamlessly, and viewport-relative drift so motion stays visible at
every scale. Full export (300 frames, ~54 MB):
`cargo run --example animate -- gif mandelbrot`; the preview above:
`-- gif mandelbrot demos --scale 2 --every 2 --suffix -preview`; stills:
`-- png mandelbrot <frame>`.

![two-source interference](demos/interference-preview.gif)

**interference** — a 150-frame phase field from two coherent point
sources, drawn by the real implicit-equation parser: contour levels of
the combined wave run through marching squares and the curve renderer —
crests in cyan/teal, troughs in lavender/violet, gold source points.
Full export (~12 MB): `cargo run --example animate -- gif interference`;
the preview above: `-- gif interference demos --scale 2 --every 2
--suffix -preview`.

### Terminal scenes

Rendered at 10×20 px per cell with the embedded JetBrains Mono (SIL OFL
1.1): anti-aliased glyphs for text and chrome, anti-aliased dot plots
for braille curves. 72 frames each. Regenerate all with
`cargo run --example animate -- gif all demos`.

![rotating cube](demos/cube.gif)

**cube** — the 12 edges of a cube as parametric curves, spun by rotation
slider `a` (also animates live in the TUI: press `a`).

![accretion disk](demos/accretion-disk.gif)

**accretion-disk** — differential rotation around a black hole: shearing
comet streaks on a heat ramp, each band's rotation an integer multiple of
the loop phase (Kepler's r^-3/2 law), so frame 72 is frame 0 exactly.

![harmonograph](demos/harmonograph.gif)

**harmonograph** — two coupled damped pendulums per axis, slider `p`
drifting the phase of the second term.

## Keys and mouse

The `>` marker identifies the active slider. Each drag or animation run takes one undo.

| Input | Action |
|---|---|
| `i` | add expression (input bar) |
| `e` | edit selected curve |
| `v` | toggle selected curve visibility |
| `d` | delete focused definition or selected curve |
| `Tab` / `Shift-Tab` | cycle selected curve |
| `Shift+J` / `Shift+K` | move selected curve down / up (draw order, shading stack) |
| `Enter` | commit input |
| (while typing) | dark-gray ghost preview of the expression paints into the plot |
| `Tab` (while typing) | expand `sum`/`prod`/`int` into a slot template; walk slots |
| `←` / `→` (while typing) | move caret in the input |
| `↑` / `↓` (while typing) | recall input history |
| `Home` / `End` (while typing) | jump to start / end of input |
| `Backspace` / `Delete` (while typing) | delete char at caret |
| arrows (view) | pan |
| `+` / `-` | zoom in / out |
| mouse scroll | scroll the panel under the pointer or zoom over the plot |
| mouse drag | adjust a slider or pan the plot |
| mouse hover / click | trace nearest curve point `(x, y)` |
| mouse click on sidebar row | select that curve |
| mouse click on selected row | edit that curve |
| mouse click on `●` / `○` swatch | toggle that curve's visibility |
| mouse drag on `┃` divider | resize the sidebar / plot split |
| `[` / `]` | adjust active slider parameter by its step (default ±0.1) |
| `,` / `.` | switch to previous / next slider parameter |
| `s` | save session to `~/.local/share/graphrat/session.gr` |
| `o` | load session from the same file |
| `x` | export the last data list to `graphrat.csv` |
| `p` / `P` | export the view to `graphrat.png` / `graphrat.svg` |
| `u` / `Ctrl+Z` | undo the last document edit |
| `U` / `Ctrl+Y` | redo |
| `c` | cycle color palette (Desmos, colorblind-safe, …) |
| `=` | toggle equal aspect (1:1 world units on screen) |
| `g` | reset view |
| `h` | toggle help (arrows, Page Up/Down, Home/End or wheel to scroll) |
| `l` | filter the function library, then click a row or press Enter to load it |
| `t` | value table with Tab for columns, Page Up/Down or wheel for rows, `[` / `]` for step, `0` to reset |
| `r` / `Shift+R` | record macro / replay macro |
| `Esc` | close the current editor or panel, clear trace, pins or definition focus, then quit |
| `q` / `Ctrl+C` | quit |

## Theme and transparency

graphrat is **transparent by default**: every surface falls back to your
terminal's background, so your wallpaper or opacity shows through. To paint
the solid Catppuccin Mocha palette instead, set `transparent = false` in
`~/.config/graphrat/config.toml`, or launch with `--opaque`:

```toml
[theme]
transparent = true     # default — false paints the palette below
canvas_bg = "#11111b"  # crust    — plot surface (deepest layer)
panel_bg = "#1e1e2e"   # base     — sidebar + help card
bar_bg = "#181825"     # mantle   — header + status bars
select_bg = "#313244"  # surface0 — selected sidebar row

[ui]
markers = "unicode"    # "ascii" falls back to r/i/*/o marker glyphs
```

Colors accept `#rgb`, `#rrggbb`, or `"default"` (terminal default). Curves
cycle through the Mocha accents; `c` switches to the colorblind-safe
Okabe–Ito palette. `markers = "ascii"` replaces the analysis glyphs
(◇ ◆ ● ○ ▴ ▾) with plain ASCII for terminals that can't render them.
`--config <path>` points at an alternate config file.

## Tests and demo exports

These commands are optional. Run them in the folder containing `Cargo.toml`.

- `cargo test --locked` runs the test suite.
- `cargo run --locked --example animate -- gif all demos` regenerates the demo GIFs.

## License

MIT — see [LICENSE](LICENSE).
