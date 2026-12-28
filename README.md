# graphrat

An extremely lightweight Desmos-style graphing calculator for the terminal.

> **Status: M0–M6 complete, plus the Desmos-parity stretch.** Expression
> parser (29 trig/hyperbolic/inverse functions, `mod`/`gcd`/`lcm`/`nCr`/`nPr`,
> `atan2`/`hypot`,
> list stats, big operators), multi-curve plotting, viewport controls, mouse
> tracing, points/polar/parametric curves, implicit equations, inequality
> shading, `{...}` domain restrictions, data lists with least-squares
> regression, point lists `[(1, 2), (3, 4)]`, isometric 3D surfaces
> `z = f(x, y)`, live preview while typing,
> slider parameters, automatic root/intersection markers,
> **user-defined variables and functions** (`a = 3`, `g(x) = x^2`),
> **Desmos-style visual math** (paper-stacked fractions, ∑/∏/∫ with bounds,
> stacked exponents, Tab slot templates for sums/products/integrals, constants
> shown as `= value` instead of plotted), the full Greek alphabet, and
> `√`/`∫`/`∑`/`∏` symbol input —
> plus a btop/tuicord inspired interface. All in a single static binary with
> no runtime dependencies.

## Why

Desmos is excellent but heavy and browser-bound. graphrat aims to be the same
core idea — an expression list on the left, a graph on the right, instant
pan/zoom, hover-to-trace — as a single static binary that runs in any
terminal, over SSH, on a potato. No web app, no Electron, no node_modules:
just rust and a terminal.

## Features

- **Expression parser** — Pratt parser with `+ - * / ^`, unary minus,
  implicit multiplication (`2x`, `3(x+1)`, `(x+1)(x-1)`), right-associative
  `^`, 29 functions (`sin cos tan csc sec cot` + hyperbolic + inverse forms,
  `exp ln log sqrt abs floor ceil sign min max`), number-theory helpers
  (`mod`, `gcd`, `lcm`, `nCk`, `nPk`, `nthroot`, `atan2`, `hypot`), list statistics
  (`mean median stdev sum prod min max` over `[...]` lists), constants
  (`pi e tau`, φ aliases θ), `|x|` absolute-value bars, `sin⁻¹` inverse
  syntax, and Unicode math input (`√`, `∫`, `∑`, `∏`, `≤ ≥ ≠ · × −`, the
  full Greek alphabet) — parse errors surfaced in the status bar.
- **Curve kinds** — explicit `y = f(x)`, points `(2, 3)`, polar `r = f(theta)`,
  parametric `(x(t), y(t))`, implicit `x^2+y^2=1` (marching squares), and
  inequalities `y > x^2` (shaded region + dashed boundary); points render as
  labeled markers and snap to the mouse trace. See [Curve types](#curve-types).
- **Live preview** — while typing an expression, a dark-gray ghost of the
  curve is painted into the plot; it vanishes on commit or invalid input.
- **Function library** — `l` opens a searchable palette of example
  expressions (basics → trig → polar/parametric/implicit → data → calculus →
  sliders → definitions); type to filter, ↑/↓ select, Enter loads the
  highlighted example into the input bar.
- **Isometric 3D** — `z = f(x, y)` plots a wireframe surface mesh: the
  grid is sampled over the visible x/y domain and projected onto 30° axes
  with z lifting, then fit to the plot area like any other curve. Pan/zoom
  re-domain the surface. SVG export carries the mesh out too.
- **Domain restrictions** — any curve takes a trailing `{...}` condition:
  `x^2 {x >= 0}`, piecewise `-1 <= x <= 1`, holes `(x^2-4)/(x-2) {x != 2}`
  (open-circle markers at removable discontinuities).
- **Analysis** — data lists `[1, 2, 7, 10]` plot as ● points; point lists
  `[(1, 2), (3, 4)]` plot static scatter dots (CSV-style data import);
  `y~<model>`
  fits the last list by least squares — polynomial (`y~mx+b`, `y~ax^2+bx+c`),
  logarithmic (`y~a+b*ln(x)`), exponential (`y~a*b^x`), power (`y~a*x^b`),
  and logistic (`y~c/(1+e^(-x+b))`) shapes; single-letter sliders (`y=ax^2`)
  adjust live with `[` `]` and `,` `.`; roots ◇, intersections ◆, and local
  extrema ▴/▾ are marked automatically.
- **Calculus** — summation (`sum(k=1..100, k)`), definite integrals
  (`int(sin(x), x, 0, pi)`, composite Simpson with Richardson refinement),
  and derivatives (`d/dx (x^3-3x)` or postfix `(x^3-3x)'`, central
  differences). Type `sum`, `prod`, or `int` and press `Tab` to expand a
  Desmos-style slot template — walk the slots with `Tab` and fill bounds
  and body like a form; the committed text stays valid math even
  half-filled. Expressions that evaluate to a constant (definite
  integrals, numeric sums) show their answer inline in the sidebar
  (`∫₀² x² dx = 2.667`) instead of plotting a flat line to hunt for.
  Bound indices stay local: a slider named `k` never leaks
  into `sum(k=1..n, ...)`, and `d/dx int(t^2, t, 0, x)` plots the
  accumulation function x³/3.
- **User definitions** — `a = 3` defines a variable, `g(x) = x^2` defines a
  function; both are reusable in every expression (`y = a*g(x)`), re-resolve
  live when a definition changes, nest arbitrarily (`h(x) = g(2x)`), and
  error safely on circular definitions. Single-letter names only (a–z, A–Z,
  Greek), reserved names (`x y r t theta phi pi e tau`) excluded.
  A bounded variant — `a = 2 [0, 6.283, 0.1]` — instead seeds `a` as a
  slider parameter with a custom range and nudge step (the initial value
  must be constant); `[`/`]` then nudge by that step, the inline slider
  bar spans the custom range, and the animation ping-pongs within it. A
  plain redefinition (`a = 5`) clears the bounds.
- **Visual math rendering** — the sidebar typesets expressions the way
  they look on paper: fractions stack over multiple compact lines
  (numerator, bar, denominator), `∑`/`∏`/`∫` collapse to one line
  (`∫₀¹ x² dx`), exponents render as superscripts (`x²`), subscripts
  (`log₂`), radicals (`√x`), and Greek letters (π, θ) — and constant
  expressions (definite integrals, numeric sums) show their answer
  inline (`= 2.667`). Each row is colored with its curve's color, with
  windowing so long stacks stay visible.
- **Sessions & export** — `s`/`o` save and reload the whole workspace
  (curves, parameters, viewport, palette, selection) to
  `~/.local/share/graphrat/session.gr`; `x` exports the last data list to
  `graphrat.csv`; `p`/`P` export the current view as `graphrat.png` /
  `graphrat.svg` (vectors with tick labels and a legend for the SVG, a
  1200 px raster matched to the view aspect for the PNG). Color palettes
  cycle with `c` (including a colorblind-safe set); `=` toggles
  equal-aspect plotting.
- **Undo / redo** — `u` / `Ctrl+Z` undo and `U` / `Ctrl+Y` redo document
  edits: adds, edits, deletes, visibility toggles, and slider changes. A
  session load is one undoable step. View state (pan, zoom, palette) is
  deliberately not part of the history.
- **Multi-curve plotting** — each expression gets its own Desmos-palette
  color; toggle visibility, edit, delete, and cycle selection from the
  sidebar.
- **Smooth braille rendering** — curves are rasterized into braille dots
  (2×4 sub-cell resolution per character) for smooth, thin strokes instead
  of blocky glyphs, with asymptote breaks so `1/x` and `tan(x)` don't draw
  vertical connector lines.
- **Desmos-style layout** — rounded borders, muted grid, adaptive tick
  labels (power-of-two steps, ≤ 12 lines per axis) with canvas-colored halos
  so they stay readable over curves and grid lines.
- **Responsive full-terminal UI** — header bar (wordmark + live viewport
  extents), expression sidebar with color swatches and a highlighted selected
  row, and a status bar; every region scales with the terminal, from a 40-col
  pane up to a 200-col window.
- **Layered dark theme** — the plot canvas sits deepest, panels one step up,
  bars another (btop-style depth), with the Desmos curve palette brightened
  for dark backgrounds.
- **Modal help overlay** — dimmed backdrop, centered rounded card, compact
  key/mouse/expression reference.
- **Mouse support** — hover or click near a curve to trace the nearest
  point and read its `(x, y)`; drag to pan; click a sidebar row to select
  it, click it again to edit it, click its `●` swatch to toggle visibility;
  drag the `┃` divider to resize the sidebar; scroll to zoom. Keyboard
  remains fully sufficient (and faster) for everything.
- **Viewport controls** — arrows pan, `+`/`-` zoom (or scroll), `g` resets.
- **Input UX** — no forced `y =` prompt (any curve form types directly),
  caret editing (`←`/`→`, insert mid-expression), `↑`/`↓` history recall,
  and `pi`/`theta` displayed as π/θ (pasting the symbols works too).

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

Variables are scoped per form: `theta` only appears in polar right-hand
sides, `t` only in parametric components, and tuple points take constants
(no `x`). In explicit and implicit forms, single letters that aren't `x`
or `y` are slider parameters (`y=ax^2`, `a*x+b`). `pi` and `e` work
everywhere; everything else from the expression parser (functions,
implicit multiplication, `^`) is available in each form.

There is no forced `y =` prompt — the input line takes any curve form
directly. Whole-word `pi` and `theta` display as their symbols (π, θ)
everywhere (input line, sidebar); pasting the symbols works too — `π`
tokenizes as `pi`, `θ` as `theta`.

## Demos

Rendered headlessly — these are the actual terminal output of the app, no
screenshots. Braille-smooth curves, paper-stacked fractions, constants
shown as `= value`, automatic roots ◇ / intersections ◆ / extrema ▴▾.
Regenerate with `cargo run --example dump -- all` (print every
scenario) or `cargo run --example dump -- readme` (print this section).
Scenarios: `default`, `zoom`, `trace`, `edit`, `hidden`, `error`, `help`,
`wide`, `m2`, `m3`, `m4`, `m6`, `paper`, `surface`. For a full-color showcase of the theme
(24-bit ANSI):
`cargo run --example dump -- ansi | less -R`.

### default — sin(x), x², 1/x in the Desmos palette

```text
 graphrat v0.18.0 roots/ext/int: (-9.425, 0) (-6.283, 0) (-3. rad x [-10.0, 10.0]   y [-10.0, 10.0]
╭ Expressions · 3 ──────╮╭─────────────────────────────────────────────────────────────────────────╮
│ ● sin(x)              ┃│┼──────┼──────┼──────┼──⠈⣇───┼───10─⢸──────┼───⣸⠁──┼──────┼──────┼──────┼│
│ ● x²                  ┃││      │      │      │   ⠸⡄  │      ⢸      │  ⢠⠇   │      │      │      ││
│ ● 1/x                 ┃│┼──────┼──────┼──────┼────⢳──┼────8─⠸⡄─────┼──⡜────┼──────┼──────┼──────┼│
│ + Add Expression      ┃││      │      │      │    ⠈⣇ │      │⡇     │ ⣸⠁    │      │      │      ││
│                       ┃│┼──────┼──────┼──────┼─────⠸⡄┼────6─┼⡇─────┼⢠⠇─────┼──────┼──────┼──────┼│
│                       ┃││      │      │      │      ⢹⡀      │⡇     ⢀⡏      │      │      │      ││
│                       ┃│┼──────┼──────┼──────┼───────⢳⡀───4─┼⢱────⢀⡞───────┼──────┼──────┼──────┼│
│                       ┃││      │      │      │       │⠳⡄    │⠸⡄  ⢠⠞│       │      │      │      ││
│                       ┃│┼──────┼──────┼──────┼───────┼─⠙⣆─2─┼─⠹⣄⡀⠋─┼───────┼──────┼──────┼──────┼│
│                       ┃│⠦⣄⡀    │     ⢀⡠⠖⠚⠉⠉▴⠉⠙⠒⠦⣄⡀   │  ⠈⠳⢤⣀⣀⣀⡤◆◆⠓▴⠲⠤⠤◆⠤⠤⠤⠤⣄⣀⣀⣀⣀⣀⣀⣀⣀◆⣀⣀⣀⣀▴⣀⣀⣀⣀◆⣀⣀│
│                       ┃│⠉⠉◆⠉⠉⠉⠉⠉⠉⠉⠉⠉◆◇⠉⠉⠉⠉⠉⠉⠉⠙⠒⠒⠒◇◆⠒⠒⠦⠤⢤◆⡤⠴⠚◆──────┼───◇⠙⠲⠤⣄⣀⣀⣀⣀⡤⠴⠚◇─────┼────◇⠙⠶│
│                       ┃│-10    -8     -6     -4      -2 ⠈⠙0 │      2       4 ▾    6      8      ││
│                       ┃│┼──────┼──────┼──────┼───────┼───-2⡆┼──────┼───────┼──────┼──────┼──────┼│
│                       ┃││      │      │      │       │     ⢇│      │       │      │      │      ││
│                       ┃│┼──────┼──────┼──────┼───────┼───-4⢸┼──────┼───────┼──────┼──────┼──────┼│
│                       ┃││      │      │      │       │     ⢸│      │       │      │      │      ││
│                       ┃│┼──────┼──────┼──────┼───────┼───-6⢸┼──────┼───────┼──────┼──────┼──────┼│
│                       ┃││      │      │      │       │     ⠈⡆      │       │      │      │      ││
│                       ┃│┼──────┼──────┼──────┼───────┼───-8─⡇──────┼───────┼──────┼──────┼──────┼│
│                       ┃│┼──────┼──────┼──────┼───────┼──-10─⡇──────┼───────┼──────┼──────┼──────┼│
╰───────────────────────╯╰─────────────────────────────────────────────────────────────────────────╯
 i add · e edit · v hide · d delete · Tab select · h help · q quit         hover trace · wheel zoom
```
### trace — mouse click near the sin(x) peak snaps to the curve, shows (x, y)

```text
 graphrat v0.18.0                                             rad x [-10.0, 10.0]   y [-10.0, 10.0]
╭ Expressions · 3 ──────╮╭─────────────────────────────────────────────────────────────────────────╮
│ ● sin(x)              ┃│┼──────┼──────┼──────┼──⠈⣇───┼───10─┼──────┼───⣸⠁──┼──────┼──────┼──────┼│
│ ● x²                  ┃││      │      │      │   ⠸⡄  │      │      │  ⢀⠇   │      │      │      ││
│ ● 1/x                 ┃│┼──────┼──────┼──────┼────⢳──┼────8─┼⡄─────┼──⡜────┼──────┼──────┼──────┼│
│ + Add Expression      ┃││      │      │      │    ⠈⣇ │      ⠨⡇     │ ⣰⠁    │      │      │      ││
│                       ┃│┼──────┼──────┼──────┼─────⠸⡄┼────6─⢨⡇─────┼⢠⠇─────┼──────┼──────┼──────┼│
│                       ┃││      │      │      │      ⠹⡀      ⢐⢱     ⢀⡏      │      │      │      ││
│                       ┃│┼──────┼──────┼──────┼───────⢳⡀───4─⢐⢸────⢀⡞───────┼──────┼──────┼──────┼│
│                       ┃││      │      │      │       │⠳⡄    ⠰⠘⡄  ⢀⠞│       │      │      │      ││
│                       ┃│┼──────┼──────┼──────┼───────┼─⠙⣆─2─⠨─⠹⢄⡀⠋─┼(1.571, 1)────┼──────┼──────┼│
│                       ┃│⠦⣄⡀    │     ⢀⡠⠔⠚⠉⠉⠉⠉⠙⠒⠦⣄⡀   │  ⠈⠳⢤⣀⠨⣀⡤⠞⠉⠓●⠲⠤⠤⠤⠤⠤⠤⠤⣄⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀│
│                       ┃│⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠙⠒⠒⠒⠒⠒⠒⠒⠦⠤⢤⣀⡤⠴⠚⡊──────┼───⠈⠙⠲⠤⣄⣀⣀⣀⣀⡤⠴⠚⠁─────┼────⠈⠙⠶│
│                       ┃│-10    -8     -6     -4      -2 ⠈⠑0 ⡂      2       4      6      8      ││
│                       ┃│┼──────┼──────┼──────┼───────┼───-2⡆⠆──────┼───────┼──────┼──────┼──────┼│
│                       ┃││      │      │      │       │     ⡇⠅      │       │      │      │      ││
│                       ┃│┼──────┼──────┼──────┼───────┼───-4⢇⠅──────┼───────┼──────┼──────┼──────┼│
│                       ┃││      │      │      │       │     ⢸⡃      │       │      │      │      ││
│                       ┃│┼──────┼──────┼──────┼───────┼───-6⢸⡂──────┼───────┼──────┼──────┼──────┼│
│                       ┃││      │      │      │       │     ⠈⠂      │       │      │      │      ││
│                       ┃│┼──────┼──────┼──────┼───────┼───-8─┼──────┼───────┼──────┼──────┼──────┼│
│                       ┃│┼──────┼──────┼──────┼───────┼──-10─┼──────┼───────┼──────(1.644, 0.500)┼│
╰───────────────────────╯╰─────────────────────────────────────────────────────────────────────────╯
 i add · e edit · v hide · d delete · Tab select · h help · q quit         hover trace · wheel zoom
```
### help — key + mouse help overlay

```text
 graphrat v0.18.0 r╭────────────────────── graphrat help ───────────────────────╮   y [-10.0, 10.0]
╭ Expressions · 3 ─│                                                            │──────────────────╮
│ ● sin(x)         │ Navigation                                                 │───┼──────┼──────┼│
│ ● x²             │  Arrows pan · +/- zoom · g reset view                      │   │      │      ││
│ ● 1/x            │  Alt+arrows rotate 3D surface (z = f(x, y))                │───┼──────┼──────┼│
│ + Add Expression │  Tab select · i add · e edit selected                      │   │      │      ││
│                  │  Shift+J/K move selected curve up/down                     │───┼──────┼──────┼│
│                  │  while typing: ←→ caret · ↑↓ history · Tab templates       │   │      │      ││
│                  │  v hide/show · d delete · h help · l library               │───┼──────┼──────┼│
│                  │  q / Esc quit                                              │   │      │      ││
│                  │                                                            │───┼──────┼──────┼│
│                  │ Mouse                                                      │⣀⣀⣀⣀⣀◆⣀⣀⣀⣀▴⣀⣀⣀⣀◆⣀⣀│
│                  │  hover traces · click pins/selects · wheel zooms           │⣀⡤⠴⠚◇─────┼────◇⠙⠶│
│                  │  drag pans · sidebar clicks select · re-click edits        │   6      8      ││
│                  │  click ● toggles visibility · drag ┃ resizes panels        │───┼──────┼──────┼│
│                  │                                                            │   │      │      ││
│                  │ Expressions                                                │───┼──────┼──────┼│
│                  │  y = f(x):  x^2, sin(x), 1/(x-2)                           │   │      │      ││
│                  │  point (a, b):  (2, 3), (pi, e)                            │───┼──────┼──────┼│
│                  │  polar r = f(theta):  r=cos(2theta)                        │   │      │      ││
│                  │  parametric:  (cos(t), sin(t)) · [0, 2pi] sets domain      │───┼──────┼──────┼│
│                  │  surface z = f(x, y):  z=x^2+y^2 → isometric wireframe     │───┼──────┼──────┼│
╰──────────────────│  implicit:  x^2+y^2=1  ·  y>x^2 shades                     │──────────────────╯
 i add · e edit · v╰───────────────── ↑↓ scroll · h/Esc close ──────────────────╯trace · wheel zoom
```
### wide — fills a larger terminal: header bar, sidebar, status bar

```text
 graphrat v0.18.0 roots/ext/int: (-9.425, 0) (-6.283, 0) (-3.142, 0) (0, 0)                           rad x [-10.0, 10.0]   y [-10.0, 10.0]
╭ Expressions · 4 ────────────────╮╭───────────────────────────────────────────────────────────────────────────────────────────────────────╮
│ ● sin(x)                        ┃│┼─────────┼─────────┼─────────┼────⢧─────┼──────10─┼⡇────────┼─────⡼⡏───┼─────────┼─────────┼─────────┼│
│ ● x²                            ┃││         │         │         │    ⠸⡄    │         │⡇        │    ⢠⢰⠁   │         │         │         ││
│ ● 1/x                           ┃││         │         │         │     ⢳    │         │⡇        │    ⡞⡏    │         │         │         ││
│ ● 2^(x)                         ┃│┼─────────┼─────────┼─────────┼─────⠘⡆───┼───────8─┼⡇────────┼───⢰⣸⠁────┼─────────┼─────────┼─────────┼│
│ + Add Expression                ┃││         │         │         │      ⢹   │         │⡇        │   ⢀⠇     │         │         │         ││
│                                 ┃││         │         │         │       ⣇  │         │⡇        │  ⣸⡞      │         │         │         ││
│                                 ┃│┼─────────┼─────────┼─────────┼───────⠸⡄─┼───────6─┼⡇────────┼─⢠⣸⠁──────┼─────────┼─────────┼─────────┼│
│                                 ┃││         │         │         │        ⢳ │         │⢣        │ ⣰⠃       │         │         │         ││
│                                 ┃││         │         │         │        ⠈⢧│         │⢸        │⣰⠃        │         │         │         ││
│                                 ┃│┼─────────┼─────────┼─────────┼─────────⠘⣆───────4─┼⢸────────◆⠃─────────┼─────────┼─────────┼─────────┼│
│                                 ┃││         │         │         │          ⠸⡄        │⠘⡄     ⢀⡴⠁          │         │         │         ││
│                                 ┃││         │         │         │          │⠹⡄       │ ⣇    ⣠⠞⠏│          │         │         │         ││
│                                 ┃│┼─────────┼─────────┼─────────┼──────────┼─⠹⡄────2─┼─⠸⡄─⣠⠞⠁⠏─┼──────────┼─────────┼─────────┼─────────┼│
│                                 ┃││         │         │         │          │  ⠙⣆     │ ⣀◆⠚⠁⣰⠋  │          │         │         │         ││
│                                 ┃││         │         │ ⢀⣠⠤⠖⠒▴⠒⠦⢤⣀         │   ⠈⢳⡀⣀⣠⠤⠖⠋⠁⢀⠈◆◆⣄▴⠒⠦⠤⣄⡀       │         │    ⣀⡤⠤⠖▴⠒⠲⠤⣄⣀     ││
│                                 ┃│⣀⣀◆⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀◆⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀◆⣀⣀⣠⠤⠤⠤⠤⠴⠒⠒⠚⠉◆⠲⣄⣀⣀⣀⣠⠖⠋   ⠈⠉⠉⠓⠒⠒◆⠒⠲⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤◆⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀◆⣀⣀⣀│
│                                 ┃│⠉⠉◇◆⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉◆◇⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒◇⠤◆⠤⠤⢤⣀⣀⡀────⣠⠴⠚◆─────────┼─────◇⠓⠦⣄⡀┼───────⣀⡤⠖◇────────┼───────◇⠲⣤│
│                                 ┃│-10   ⠉⠙⠒⠦-8⠴⠒⠚⠉    -6        -4      ⠈⠙⠒-2▾⠙◆⢦⡀⠁0 │         2         ⠉4⠲⠤▾⠤⠴⠒⠋⠁ 6         8         ││
│                                 ┃││         │         │         │          │     ⠙⢆  │         │          │         │         │         ││
│                                 ┃│┼─────────┼─────────┼─────────┼──────────┼──────-2─┼─────────┼──────────┼─────────┼─────────┼─────────┼│
│                                 ┃││         │         │         │          │       ⢹ │         │          │         │         │         ││
│                                 ┃││         │         │         │          │       ⠘⡄│         │          │         │         │         ││
│                                 ┃│┼─────────┼─────────┼─────────┼──────────┼──────-4⡇┼─────────┼──────────┼─────────┼─────────┼─────────┼│
│                                 ┃││         │         │         │          │        ⡇│         │          │         │         │         ││
│                                 ┃││         │         │         │          │        ⢳│         │          │         │         │         ││
│                                 ┃│┼─────────┼─────────┼─────────┼──────────┼──────-6⢸┼─────────┼──────────┼─────────┼─────────┼─────────┼│
│                                 ┃││         │         │         │          │        ⢸│         │          │         │         │         ││
│                                 ┃││         │         │         │          │        ⢸│         │          │         │         │         ││
│                                 ┃│┼─────────┼─────────┼─────────┼──────────┼──────-8⢸┼─────────┼──────────┼─────────┼─────────┼─────────┼│
│                                 ┃││         │         │         │          │        ⢸│         │          │         │         │         ││
│                                 ┃││         │         │         │          │        ⢸│         │          │         │         │         ││
│                                 ┃│┼─────────┼─────────┼─────────┼──────────┼─────-10⢸┼─────────┼──────────┼─────────┼─────────┼─────────┼│
╰─────────────────────────────────╯╰───────────────────────────────────────────────────────────────────────────────────────────────────────╯
 i add · e edit · v hide · d delete · Tab select · h help · q quit                                                 hover trace · wheel zoom
```
### m2 — parametric circle, polar cardioid, point (2, 3)

```text
 graphrat v0.18.0                                             rad x [-10.0, 10.0]   y [-10.0, 10.0]
╭ Expressions · 3 ──────╮╭─────────────────────────────────────────────────────────────────────────╮
│ ● (cos(t), sin(t))    ┃│┼──────┼──────┼──────┼───────┼───10─┼──────┼───────┼──────┼──────┼──────┼│
│ ● r = 1 + sin(θ)      ┃││      │      │      │       │      │      │       │      │      │      ││
│ ● (2, 3)              ┃│┼──────┼──────┼──────┼───────┼────8─┼──────┼───────┼──────┼──────┼──────┼│
│ + Add Expression      ┃││      │      │      │       │      │      │       │      │      │      ││
│                       ┃│┼──────┼──────┼──────┼───────┼────6─┼──────┼───────┼──────┼──────┼──────┼│
│                       ┃││      │      │      │       │      │      │       │      │      │      ││
│                       ┃│┼──────┼──────┼──────┼───────┼────4─┼──────┼─(2, 3)┼──────┼──────┼──────┼│
│                       ┃││      │      │      │       │      │      ●       │      │      │      ││
│                       ┃│┼──────┼──────┼──────┼───────┼─⢀⡴⠚2⠉⠉⠉⠉⠓⢦⡀─┼───────┼──────┼──────┼──────┼│
│                       ┃││      │      │      │       │ ⠸⣄⠖⠋⠉⠉⠉⠙⠲⣠⠇ │       │      │      │      ││
│                       ┃│┼──────┼──────┼──────┼───────┼──⠈⠉⠙⠉⠉⠉⠋⠉⠁──┼───────┼──────┼──────┼──────┼│
│                       ┃│-10    -8     -6     -4      -2   0 ⠈      2       4      6      8      ││
│                       ┃│┼──────┼──────┼──────┼───────┼───-2─┼──────┼───────┼──────┼──────┼──────┼│
│                       ┃││      │      │      │       │      │      │       │      │      │      ││
│                       ┃│┼──────┼──────┼──────┼───────┼───-4─┼──────┼───────┼──────┼──────┼──────┼│
│                       ┃││      │      │      │       │      │      │       │      │      │      ││
│                       ┃│┼──────┼──────┼──────┼───────┼───-6─┼──────┼───────┼──────┼──────┼──────┼│
│                       ┃││      │      │      │       │      │      │       │      │      │      ││
│                       ┃│┼──────┼──────┼──────┼───────┼───-8─┼──────┼───────┼──────┼──────┼──────┼│
│                       ┃│┼──────┼──────┼──────┼───────┼──-10─┼──────┼───────┼──────┼──────┼──────┼│
╰───────────────────────╯╰─────────────────────────────────────────────────────────────────────────╯
 i add · e edit · v hide · d delete · Tab select · h help · q quit         hover trace · wheel zoom
```
### m3 — implicit circle, shaded inequality (dashed boundary), line with a hole at (2, 4)

```text
 graphrat v0.18.0                                             rad x [-10.0, 10.0]   y [-10.0, 10.0]
╭ Expressions · 3 ──────╮╭─────────────────────────────────────────────────────────────────────────╮
│ ● x^2+y^2=1           ┃│┼──────┼──────┼──────┼─⠘⡆········10··············──┼──────┼───⣠⠴⠚⠉──────┼│
│ ● y > x² − 2          ┃││      │      │      │  ⠁·······················⡆  │      ⣀⡤⠖⠋⠁  │      ││
│ ● (x² − 4)/(x − 2)  … ┃│┼──────┼──────┼──────┼───⣄········8············⠘⠁──┼──⢀⣠⠴⠋⠁──────┼──────┼│
│ + Add Expression      ┃││      │      │      │   ⠸⠄····················    ⣀⡴⠚⠉   │      │      ││
│                       ┃│┼──────┼──────┼──────┼─────·······6···········⡞⣀⡤⠖⠋⠁──────┼──────┼──────┼│
│                       ┃││      │      │      │     ⣇···············⢀⣠⠴⠚⠁   │      │      │      ││
│                       ┃│┼──────┼──────┼──────┼─────⠈······4·····⣀⡴⠚○⢠⠄─────┼──────┼──────┼──────┼│
│                       ┃││      │      │      │      ⢠⡀······⢀⡤⠖⠋⠁···⠋      │      │      │      ││
│                       ┃│┼──────┼──────┼──────┼───────⠳··⢀⣠2⠚⠉·····⢀┼───────┼──────┼──────┼──────┼│
│                       ┃││      │      │      │       ⣀⡤⠞⠉⡴⠚⠉⠉⠉⠓⢦⡀⢠⠞│       │      │      │      ││
│                       ┃│┼──────┼──────┼──────┼───⢀⡤⠖⠋⠁─⠙⣆⠳⢤⣀⣀⣀⡤⠞⠁⠈─┼───────┼──────┼──────┼──────┼│
│                       ┃│-10    -8     -6     -4⠴⠚⠉   -2 ⠈⠁0··⣀⡤⠖   2       4      6      8      ││
│                       ┃│┼──────┼──────┼───⣀⡤⠞⠉───────┼───-2─┼──────┼───────┼──────┼──────┼──────┼│
│                       ┃││      │      ⢀⣠⠖⠋⠁  │       │      │      │       │      │      │      ││
│                       ┃│┼──────┼──⢀⣠⠴⠚⠉──────┼───────┼───-4─┼──────┼───────┼──────┼──────┼──────┼│
│                       ┃││      ⣀⡤⠖⠋   │      │       │      │      │       │      │      │      ││
│                       ┃│┼──⢀⣠⠖⠋⠁──────┼──────┼───────┼───-6─┼──────┼───────┼──────┼──────┼──────┼│
│                       ┃│⣠⠴⠚⠉   │      │      │       │      │      │       │      │      │      ││
│                       ┃│⠁──────┼──────┼──────┼───────┼───-8─┼──────┼───────┼──────┼──────┼──────┼│
│                       ┃│┼──────┼──────┼──────┼───────┼──-10─┼──────┼───────┼──────┼──────┼──────┼│
╰───────────────────────╯╰─────────────────────────────────────────────────────────────────────────╯
 i add · e edit · v hide · d delete · Tab select · h help · q quit         hover trace · wheel zoom
```
### m4 — data list ●, least-squares fit y~mx+b, slider parabola 0.5x²-2 with root markers ◇

```text
 graphrat v0.18.0 roots/ext/int: (-2, 0) (2, 0) (-0, -2)      rad x [-10.0, 10.0]   y [-10.0, 10.0]
╭ Expressions · 3 ──────╮╭─────────────────────────────────────────────────────────────────────────╮
│ ● [1, 2, 7, 10]       ┃│┼──────┼──────┼───⠘⡄─┼───────┼───10─┼──────┼──────⡴●─⢠⠇───┼──────┼──────┼│
│ ● y~mx+b              ┃││      │      │    ⢹⡀│       │      │      │     ⡼⠁│⢀⡏    │      │      ││
│   [R² = 0.948]        ┃│┼──────┼──────┼─────⢳⡀───────┼────8─┼──────┼───⢀⡞⠁─⢀⡞─────┼──────┼──────┼│
│   [m = 3.2]           ┃││      │      │      ⢧       │      │      │  ⢀●   ⡼      │      │      ││
│   [b = -3]            ┃│┼──────┼──────┼──────⠈⢧──────┼────6─┼──────┼─⢠⠏───⡼⠁──────┼──────┼──────┼│
│ ● 0.5·x² − 2          ┃││      │      │      │⠈⢧     │      │      │⣠⠏   ⡼⠁│      │      │      ││
│    a=0.5 ────●────    ┃│┼──────┼──────┼──────┼─⠈⢧────┼────4─┼──────⣰⠃───⡼⠁─┼──────┼──────┼──────┼│
│ + Add Expression      ┃││      │      │      │  ⠈⢳⡀  │      │     ⡴⠃  ⢀⡞⠁  │      │      │      ││
│                       ┃│┼──────┼──────┼──────┼────⠹⣄─┼────2─┼────⡼⠁●─⣠⠎────┼──────┼──────┼──────┼│
│                       ┃││      │      │      │     ⠘⢦⡀      │   ●⠁ ⢀⡴⠃     │      │      │      ││
│                       ┃│┼──────┼──────┼──────┼───────◇⢦⡀────┼────⢀⡴◇───────┼──────┼──────┼──────┼│
│                       ┃│-10    -8     -6     -4      -2⠉⠳⢤0⣀⣀⣀⣀⡤⠞⠉ 2       4      6      8      ││
│                       ┃│┼──────┼──────┼──────┼───────┼───-2─▾──────┼───────┼──────┼──────┼──────┼│
│                       ┃││      │      │      │       │      │      │       │      │      │      ││
│                       ┃│┼──────┼──────┼──────┼───────┼───-4─┼──────┼───────┼──────┼──────┼──────┼│
│                       ┃││      │      │      │       │      │      │       │      │      │      ││
│                       ┃│┼──────┼──────┼──────┼───────┼───-6─┼──────┼───────┼──────┼──────┼──────┼│
│                       ┃││      │      │      │       │      │      │       │      │      │      ││
│                       ┃│┼──────┼──────┼──────┼───────┼───-8─┼──────┼───────┼──────┼──────┼──────┼│
│                       ┃│┼──────┼──────┼──────┼───────┼──-10─┼──────┼───────┼──────┼──────┼──────┼│
╰───────────────────────╯╰─────────────────────────────────────────────────────────────────────────╯
 i add · e edit · v hide · d delete · Tab select · h help · q quit                          a = 0.5
```
### m6 — sin(x), its derivative d/dx sin(x) = cos(x), and its accumulation int(sin(x), x, 0, x) = 1-cos(x)

```text
 graphrat v0.18.0 roots/ext/int: (-9.425, 0) (-6.283, 0) (-3. rad x [-10.0, 10.0]   y [-10.0, 10.0]
╭ Expressions · 3 ──────╮╭─────────────────────────────────────────────────────────────────────────╮
│ ● sin(x)              ┃│┼──────┼──────┼──────┼───────┼───10─┼──────┼───────┼──────┼──────┼──────┼│
│ ● d/dx sin(x)         ┃││      │      │      │       │      │      │       │      │      │      ││
│ ● ∫(sin(x), x, 0, x)  ┃│┼──────┼──────┼──────┼───────┼────8─┼──────┼───────┼──────┼──────┼──────┼│
│ + Add Expression      ┃││      │      │      │       │      │      │       │      │      │      ││
│                       ┃│┼──────┼──────┼──────┼───────┼────6─┼──────┼───────┼──────┼──────┼──────┼│
│                       ┃││      │      │      │       │      │      │       │      │      │      ││
│                       ┃│┼──────┼──────┼──────┼───────┼────4─┼──────┼───────┼──────┼──────┼──────┼│
│                       ┃││ ▴    │      │      │   ▴   │      │      │   ▴   │      │      │    ▴ ││
│                       ┃│⠉⠉⠉⠉⠙⠲⢤⣀─────▴┼────⣀⡤⠖⠋⠉⠉⠉⠉⠙⠲⢤⣀───2─┼─────⣀⡤⠖⠋⠉⠉⠉⠉⠙⠲⢤⣀────┼▴─────⣀⡤⠖⠋⠉⠉⠉⠉│
│                       ┃│⠦⣄⡀    ⠈⠙◆⢤⣀⣀⣀⣀⣀◆◆⠋◆⠉⠙⠒⠦⣄⡀   │⠈⠙◆⢤⣀⣀▴⣀⣀◆◆⠋◆⠉⠙⠒⠦⣄   │ ⠈⠙◆⢤⣀⣀⣀⣀⣀◆◆⠋◆⠉⠙⠲⢤⣀ ││
│                       ┃│⣀⣀◇⣀◆⠴⠚◇⣀⣀⡤⠴⠚◆┼────◇⠓⠦⣄⣀⣀◇⣀◆⠴⠚◇⣀⣀⡤⠴⠚◆─────◇⠓⠦⣄⣀◇⣀⣀◆⠴⠚◇⣀⣀⡤⠴⠚◆─────◇⠓⠦⣄⣀◇⣀⣀│
│                       ┃│-10    -8     -6     -4  ▾   -2   0 │      2   ▾   4 ▾    6      8    ▾ ││
│                       ┃│┼──────┼──────┼──────┼───────┼───-2─┼──────┼───────┼──────┼──────┼──────┼│
│                       ┃││      │      │      │       │      │      │       │      │      │      ││
│                       ┃│┼──────┼──────┼──────┼───────┼───-4─┼──────┼───────┼──────┼──────┼──────┼│
│                       ┃││      │      │      │       │      │      │       │      │      │      ││
│                       ┃│┼──────┼──────┼──────┼───────┼───-6─┼──────┼───────┼──────┼──────┼──────┼│
│                       ┃││      │      │      │       │      │      │       │      │      │      ││
│                       ┃│┼──────┼──────┼──────┼───────┼───-8─┼──────┼───────┼──────┼──────┼──────┼│
│                       ┃│┼──────┼──────┼──────┼───────┼──-10─┼──────┼───────┼──────┼──────┼──────┼│
╰───────────────────────╯╰─────────────────────────────────────────────────────────────────────────╯
 i add · e edit · v hide · d delete · Tab select · h help · q quit         hover trace · wheel zoom
```
### paper — stacked fractions; constants show = value, not plotted

```text
 graphrat v0.18.0 roots/ext/int: (-9.425, 0) (-6.283, 0) (-3. rad x [-10.0, 10.0]   y [-10.0, 10.0]
╭ Expressions · 4 ──────╮╭─────────────────────────────────────────────────────────────────────────╮
│ ● sin(x)              ┃│┼──────┼──────┼──────┼───────┼───10─┼──────┼───⠙⣄──┼─────⣀⡤⠴⠚⠉⠁──┼──────┼│
│ ● (x² + 1)/(x − 2)    ┃││      │      │      │       │      │      │    ⠈⠙⠒▾⠴⠒⠒⠋⠉⠁│      │      ││
│ ● ∫₀² x² dx = 2.667   ┃│┼──────┼──────┼──────┼───────┼────8─┼──────┼───────┼──────┼──────┼──────┼│
│ ● ∑(k=1..4, k²) = 30  ┃││      │      │      │       │      │      │       │      │      │      ││
│ + Add Expression      ┃│┼──────┼──────┼──────┼───────┼────6─┼──────┼───────┼──────┼──────┼──────┼│
│                       ┃││      │      │      │       │      │      │       │      │      │      ││
│                       ┃│┼──────┼──────┼──────┼───────┼────4─┼──────░───────┼──────┼──────┼──────┼│
│                       ┃││      │      │      │       │      │     ░░       │      │      │      ││
│                       ┃│┼──────┼──────┼──────┼───────┼────2─┼────░░░───────┼──────┼──────┼──────┼│
│                       ┃│⠦⣄⡀    │     ⢀⡠⠖⠚⠉⠉▴⠉⠙⠒⠦⣄⡀   │      ⢀⡤⠖⠚⠉⠉▴⠉⠙⠒⠦⣄   │      │⣀⡤⠖⠚⠉⠉▴⠉⠙⠲⢤⣀ ││
│                       ┃│┼─◇⠓⠦⣄⣀⣀⣀⣀⡤⠴⠚◇┼──────┼───◇⠲⠤⣄⣀◆⣀⡤⠤◆▴◇⠤⣄────┼───◇⠙⠲⠤⣄⣀⣀⣀⣀⡤⠴⠚◇─────┼────◇⠙⠶│
│                       ┃│-10    -8     -6     -4  ⢀⣠⠴⠒-2   0 │ ⠈⢳⡀  2       4 ▾    6      8      ││
│                       ┃│┼──────┼──────┼──────⣀⡤⠖⠋⠉───┼───-2─┼───⢳──┼───────┼──────┼──────┼──────┼│
│                       ┃││      │      │  ⣀⡤⠖⠋⠁       │      │   ⠘⡆ │       │      │      │      ││
│                       ┃│┼──────┼─────⣀⡤⠖⠋⠁───┼───────┼───-4─┼────⢧─┼───────┼──────┼──────┼──────┼│
│                       ┃││      │ ⣀⡤⠖⠋⠁│      │       │      │    ⢸ │       │      │      │      ││
│                       ┃│┼────⣀⡤⠖⠋⠁────┼──────┼───────┼───-6─┼────⠸⡄┼───────┼──────┼──────┼──────┼│
│                       ┃││⢀⣠⠖⠋⠁ │      │      │       │      │     ⡇│       │      │      │      ││
│                       ┃│⠚⠉─────┼──────┼──────┼───────┼───-8─┼─────⡇┼───────┼──────┼──────┼──────┼│
│                       ┃│┼──────┼──────┼──────┼───────┼──-10─┼─────⡇┼───────┼──────┼──────┼──────┼│
╰───────────────────────╯╰─────────────────────────────────────────────────────────────────────────╯
 i add · e edit · v hide · d delete · Tab select · h help · q quit         hover trace · wheel zoom
```
### surface — isometric 3D wireframe: wave z = sin(x)·cos(y) over the visible x/y domain

```text
 graphrat v0.18.0                                                                           rad x [-10.0, 10.0]   y [-10.0, 10.0]
╭ Expressions · 1 ─────────────╮╭────────────────────────────────────────────────────────────────────────────────────────────────╮
│ ● z = sin(x)·cos(y)          ┃│┼────────┼─────────┼────────┼─────────┼──────10─•●●●●●───┼─────────┼────────┼─────────┼────────┼│
│ + Add Expression             ┃││        │         │        │         │   ••••••• ●●●●●● │         │        │         │        ││
│                              ┃││        │         │        │         │••••••••••••● •● •│         │        │         │        ││
│                              ┃│┼────────┼─────────┼────────┼───────••••••──••8•••─••─••••─────────┼────────┼─────────┼────────┼│
│                              ┃││        │         │        │     ••••• •••••∙∙•∙••••••••∙∙∙       │        │         │        ││
│                              ┃││        │         │        │   ••●•●•••••••••••••••●●•●•••∙•∙••●●●●●       │         │        ││
│                              ┃│┼────────┼─────────┼────●●•••••••●●●●●●•••••••6••••─•••••••••••••●●●─●●─────┼─────────┼────────┼│
│                              ┃││        │         │  •●• ••• •••  ●●●●•• •••• •••••••• •••••• ••• •• ••    │         │        ││
│                              ┃││        │         │ • •••∙ ∙• • •••• •••••• ••••••• •••••• •∙•• •••••  ∙∙  │         │        ││
│                              ┃│┼────────┼─────────••●●●••∙∙┼∙∙─∙•●●●•••∙∙──∙∙4─••••••••─•••••••••••●•••∙∙∙∙┼──•●●●───┼────────┼│
│                              ┃││        │   •••••••●● ●●●••••∙∙•●•●●●●●••∙∙∙•••●●●●•••••••••••••••• •●••••••••●●●●●● │        ││
│                              ┃││        │•••••• ••• •● ●●••••••• ●●● ●●●•••••••●●●●●●•••••••••••••••••••••••• ••●  ●●│        ││
│                              ┃│┼─────•••••••─••••─┼••••─•••┼••─•••──•┼••••─••2••──•●••••┼••••─•••••──••••••┼•••─•••••••───────┼│
│                              ┃││   •••••• •••••••••• •••••∙∙∙ ∙ • ••••• • ∙ ∙  ••••••• ∙• • •••• ••••••• ••∙∙•••••••••∙∙      ││
│                              ┃││ •••••••••∙•••••••••••••••••∙∙∙∙••●●●●●●∙∙ ∙ ∙∙•●●●●••∙∙∙∙ ∙••••••••••••••••••••••●•●•••∙∙∙∙•●●│
│                              ┃│∙••●●●●●●••••••••••••••••••••••••••●─●●●●•••••••●●─●─●●••••∙••●●●●●●••••••••••••••••●•••••••••─┼│
│                              ┃│-10    ●●-8•••••••●-6• •••••-4 •••• • -2 •••••0 • ● ● • •2••• • ● ●4●••••• •6•••••••• 8•••••   ││
│                              ┃││       ••••••• •••│••••••  ••••• ••••│••••∙•  ••••• ••••│•  ••• ••│••• ••••│ •••• •••••••     ││
│                              ┃│┼────────┼∙∙──∙••─••••••••••••••••••••••••∙∙∙-2∙••●•●••∙∙∙─∙∙∙─•••••••∙∙─∙•─•••─••••••┼────────┼│
│                              ┃││        │ ∙∙∙∙∙∙•●●●●•••∙• •••••••••••••••••••••●•●●●●••∙∙∙∙••●●●●●●●•∙∙ ∙∙•●●••••   │        ││
│                              ┃││        │   ∙∙∙•  │●●●●•••••••••●••••• ••••••••••●●  ●●•••••••● ●●│●●•••••••         │        ││
│                              ┃│┼────────┼─────────┼──●●──•••••─••●•─••••••─•-4••••─••••••─••••─•─•●─●•••─•─┼─────────┼────────┼│
│                              ┃││        │         │    •• •• ••• •••••• •••••••• •••• ••∙∙∙∙  ••• ••• •∙•  │         │        ││
│                              ┃││        │         │     ∙∙ ∙∙∙••••••••••••• ••••••••••••∙∙∙∙∙∙•●●••••∙∙    │         │        ││
│                              ┃│┼────────┼─────────┼───────∙∙∙∙••●●●●●●•••∙••-6•••••••••••••••••───┼────────┼─────────┼────────┼│
│                              ┃││        │         │        │       ●●●•••••••••●●●••••• •••••     │        │         │        ││
│                              ┃││        │         │        │         •••• •• ••• ••  ••••••       │        │         │        ││
│                              ┃│┼────────┼─────────┼────────┼─────────┼•─∙•─∙-8••••••••••┼─────────┼────────┼─────────┼────────┼│
│                              ┃││        │         │        │         │ ∙∙∙∙∙∙ •●•••••   │         │        │         │        ││
│                              ┃│┼────────┼─────────┼────────┼─────────┼───∙∙-10•┼────────┼─────────┼────────┼─────────┼────────┼│
╰──────────────────────────────╯╰────────────────────────────────────────────────────────────────────────────────────────────────╯
 i add · e edit · v hide · d delete · Tab select · h help · q quit                                       hover trace · wheel zoom
```

### animated — seamless-loop GIFs, rendered by the app itself

Each scene is a regular graphrat document — a slider-driven wireframe, a
Keplerian point-list disk, a damped harmonograph — rendered 72 frames
headlessly and encoded with the `image` crate (a dev-dependency, so the
shipped binary stays codec-free). Every loop closes exactly: frame 72 is
frame 0. Regenerate with `cargo run --example animate -- gif all demos`.

![rotating cube](demos/cube.gif)

**cube** — the 12 edges of a cube as parametric curves, spun by rotation
slider `a` (also animates live in the TUI: press space).

![accretion disk](demos/accretion-disk.gif)

**accretion-disk** — differential rotation around a black hole: 15
point-list rings on a heat ramp, phase-quantised per ring so the loop
closes exactly.

![harmonograph](demos/harmonograph.gif)

**harmonograph** — two coupled damped pendulums per axis, slider `p`
drifting the phase of the second term.

## Keys and mouse

| Input | Action |
|---|---|
| `i` | add expression (input bar) |
| `e` | edit selected curve |
| `v` | toggle selected curve visibility |
| `d` | delete last curve |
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
| mouse scroll | zoom in / out |
| mouse drag | pan the view |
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
| `h` | toggle help |
| `l` | function library overlay |
| `r` / `Shift+R` | record macro / replay macro |
| `Esc` | clear trace → close help → quit |
| `q` / `Ctrl+C` | quit |

## Theme and transparency

graphrat is **transparent by default**: every surface falls back to your
terminal's background, so your wallpaper, blur, or opacity shows through.
To paint the solid Catppuccin Mocha palette instead, set `transparent =
false` in `~/.config/graphrat/config.toml`, or launch with `--opaque`:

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
cycle through the Mocha accents (blue, red, green, mauve, peach, teal);
press `c` to switch to the colorblind-safe Okabe–Ito palette.
`markers = "ascii"` replaces the analysis glyphs (◇ root, ◆ intersection,
● point, ○ hole, ▴ max, ▾ min) with plain ASCII (`r`, `i`, `*`, `o`, `^`,
`v`) for terminals or fonts that can't render them. `--config <path>` points
at an alternate config file. The help modal keeps a solid card in transparent
mode so curves don't bleed through its text.

## Build and run

Requires a stable Rust toolchain.

```sh
cargo run                          # start the TUI (demo curve)
cargo run -- "x^2" "sin(x)"       # start with your own expressions
cargo test                         # core logic + headless render tests
cargo run --example dump -- all   # print every demo scenario
```

After `cargo install --path .`, the binary is just `graphrat`:

```sh
graphrat                     # demo curve
graphrat "tan(x)"            # one expression
graphrat "x^2 - 4" "sqrt(x)" # several, plotted together
graphrat -h                  # help
```

## License

MIT — see [LICENSE](LICENSE).
