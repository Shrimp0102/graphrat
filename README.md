# graphrat

An extremely lightweight Desmos-style graphing calculator for the terminal.

> **Status: M0 + M1 + visual redesign complete.** Expression parser,
> multi-curve plotting, viewport controls, mouse tracing, and a
> Desmos-inspired visual refresh — rounded borders, solid block-glyph
> curves, and the Desmos color palette. All in a single static binary with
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
  `^`, functions (`sin cos tan exp ln log sqrt abs floor ceil asin acos atan`),
  constants (`pi`, `e`), and parse errors surfaced in the status bar.
- **Multi-curve plotting** — each expression gets its own Desmos-palette
  color; toggle visibility, edit, delete, and cycle selection from the
  sidebar.
- **Clean block-glyph rendering** — curves are rasterized into solid block
  glyphs (no braille), with asymptote breaks so `1/x` and `tan(x)` don't
  draw vertical connector lines.
- **Desmos-style layout** — rounded borders, muted grid, adaptive tick
  labels (power-of-two steps, ≤ 12 lines per axis), expression sidebar,
  one-line status bar with live viewport bounds.
- **Mouse support** — hover or click near a curve to trace the nearest
  point and read its `(x, y)`; scroll to zoom. Keyboard remains fully
  sufficient (and faster) for everything.
- **Viewport controls** — arrows pan, `+`/`-` zoom (or scroll), `g` resets.

## Demos

Rendered headlessly (100×24) — these are the actual terminal output of the
app, no screenshots. Regenerate with `cargo run --example dump -- all`
(print every scenario) or `cargo run --example dump -- readme` (print this
section). Scenarios: `default`, `zoom`, `trace`, `edit`, `hidden`, `error`,
`help`.

### default — sin(x), x², 1/x in the Desmos palette

```text
╭────────────────────────╮╭────────────────────────────────────────────────────────────────────────╮
│graphrat                ││────────────────────────▐▖───────10─▌─────────▗▌────────────────────────│
│                        │││      │      │      │   ▙  │       ▌      │  ▜   │      │      │      ││
│▸ sin(x)                ││─────────────────────────▝▌───────8─▐────────▐▘─────────────────────────│
│  x^2                   │││      │      │      │    ▛▖│       ▐      │▗▟    │      │      │      ││
│  1/x                   ││───────────────────────────▙──────6─▐───────▜───────────────────────────│
│                        │││      │      │      │     ▝▙       ▐      ▜▘     │      │      │      ││
│i add · e edit · v hide ││────────────────────────────▐▖────4─▐▖────▗▌────────────────────────────│
│d del · Tab select      │││      │      │      │      │▛▖     │▙   ▗▟│      │      │      │      ││
│h help · q quit         ││──────────────────────────────▀▙──2──▐▄─▜▀──────────────────────────────│
│mouse trace · wheel zoom││▖      │      │▄▄▜▀▀▙▄▄     │  ▝▚▄  │▗▝▛▄▄▄▄▄▄    │      │  ▄▄▄▟▀▙▄▄▖  ││
│                        ││▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▖────▝▀▀▟▀▘────▝▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀│
│                        ││-10▝▀▀▛-8▀▀▀  -6     -4   ▀▀-2▀▀▙▖0 │      2     ▀4▛▄▄▟▀▀6      8      ▝│
│                        ││─────────────────────────────────-2─────────────────────────────────────│
│                        │││      │      │      │      │     ▛ │      │      │      │      │      ││
│                        ││─────────────────────────────────-4▌────────────────────────────────────│
│                        │││      │      │      │      │      ▌│      │      │      │      │      ││
│                        ││─────────────────────────────────-6▌────────────────────────────────────│
│                        │││      │      │      │      │      ▌│      │      │      │      │      ││
│                        ││─────────────────────────────────-8▌────────────────────────────────────│
│                        │││      │      │      │      │      ▐│      │      │      │      │      ││
│                        ││────────────────────────────────-10▐────────────────────────────────────│
╰────────────────────────╯╰────────────────────────────────────────────────────────────────────────╯
 i add · e edit · v hide · Tab select · h help · q quit             x [-10.0, 10.0]  y [-10.0, 10.0]
```
### trace — mouse click near the sin(x) peak snaps to the curve, shows (x, y)

```text
╭────────────────────────╮╭────────────────────────────────────────────────────────────────────────╮
│graphrat                ││────────────────────────▐▖───────10─▌─────────▗▌────────────────────────│
│                        │││      │      │      │   ▙  │       ▌      │  ▜   │      │      │      ││
│▸ sin(x)                ││─────────────────────────▝▌───────8─▐────────▐▘─────────────────────────│
│  x^2                   │││      │      │      │    ▛▖│       ▐      │▗▟    │      │      │      ││
│  1/x                   ││───────────────────────────▙──────6─▐───────▜───────────────────────────│
│                        │││      │      │      │     ▝▙       ▐      ▜▘     │      │      │      ││
│i add · e edit · v hide ││────────────────────────────▐▖────4─▐▖────▗▌────────────────────────────│
│d del · Tab select      │││      │      │      │      │▛▖     │▙   ▗▟│      │      │      │      ││
│h help · q quit         ││──────────────────────────────▀▙──2──▐▄─▜▀─(1.528, 0.999)───────────────│
│mouse trace · wheel zoom││▖      │      │▄▄▜▀▀▙▄▄     │  ▝▚▄  │▗▝▛▄●▄▄▄▄    │      │  ▄▄▄▟▀▙▄▄▖  ││
│                        ││▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▖────▝▀▀▟▀▘────▝▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀│
│                        ││-10▝▀▀▛-8▀▀▀  -6     -4   ▀▀-2▀▀▙▖0 │      2     ▀4▛▄▄▟▀▀6      8      ▝│
│                        ││─────────────────────────────────-2─────────────────────────────────────│
│                        │││      │      │      │      │     ▛ │      │      │      │      │      ││
│                        ││─────────────────────────────────-4▌────────────────────────────────────│
│                        │││      │      │      │      │      ▌│      │      │      │      │      ││
│                        ││─────────────────────────────────-6▌────────────────────────────────────│
│                        │││      │      │      │      │      ▌│      │      │      │      │      ││
│                        ││─────────────────────────────────-8▌────────────────────────────────────│
│                        │││      │      │      │      │      ▐│      │      │      │      │      ││
│                        ││────────────────────────────────-10▐────────────────────────────────────│
╰────────────────────────╯╰────────────────────────────────────────────────────────────────────────╯
 i add · e edit · v hide · Tab select · h help · q quit             x [-10.0, 10.0]  y [-10.0, 10.0]
```
### help — key + mouse help overlay

```text
╭────────────────────────╮╭────────────────────────────────────────────────────────────────────────╮
│graphrat                ││────────────────────────▐▖───────10─▌─────────▗▌────────────────────────│
│                        │││      │      │      │   ▙  │       ▌      │  ▜   │      │      │      ││
│▸ sin(x)           ╭ help ────────────────────────────────────────────────────╮───────────────────│
│  x^2              │graphrat help│      │      │    ▛▖│       ▐      │▗▟    │ │    │      │      ││
│  1/x              │    ││───────────────────────────▙──────6─▐───────▜───────│───────────────────│
│                   │Navigation   │      │      │     ▝▙       ▐      ▜▘     │ │    │      │      ││
│i add · e edit · v │  arrows pan · +- zoom · g reset · h help─▐▖────▗▌────────│───────────────────│
│d del · Tab select │  i add · e edit · v toggle · d delete    │▙   ▗▟│      │ │    │      │      ││
│h help · q quit    │  Tab/Shift-Tab select · Enter commit▙──2──▐▄─▜▀──────────│───────────────────│
│mouse trace · wheel│  Esc: trace → help → quit · q quit  ▝▚▄  │▗▝▛▄▄▄▄▄▄    │ │    │  ▄▄▄▟▀▙▄▄▖  ││
│                   │    ││▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▖────▝▀▀▟▀▘────▝▀▀▀▀▀▀▀▀│▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀│
│                   │Mouse│-10▝▀▀▛-8▀▀▀  -6     -4   ▀▀-2▀▀▙▖0 │      2     ▀4▛│▄▟▀▀6      8      ▝│
│                   │  hover / click a curve → trace (x, y)─-2─────────────────│───────────────────│
│                   │  scroll → zoom in / out   │      │     ▛ │      │      │ │    │      │      ││
│                   │    ││─────────────────────────────────-4▌────────────────│───────────────────│
│                   │Expressions  │      │      │      │      ▌│      │      │ │    │      │      ││
│                   │  f(x) in x:  x^2, sin(x), 2x+1, 1/(x-2)6▌────────────────│───────────────────│
│                   │  funcs: sin cos tan exp ln log sqrt abs ▌│      │      │ │    │      │      ││
│                   │         floor ceil asin acos atan─────-8▌────────────────│───────────────────│
│                   │  consts: pi e · implicit mul: 2x, 3(x+1)▐│      │      │ │    │      │      ││
│                   │         (x+1)(x-1) · -x^2 = -(x^2)───-10▐────────────────│───────────────────│
╰───────────────────│  2^3^2 = 2^(3^2) (^ right-assoc)─────────────────────────│───────────────────╯
 i add · e edit · v ╰──────────────────────────────────────────────────────────╯.0]  y [-10.0, 10.0]
```

## Keys and mouse

| Input | Action |
|---|---|
| `i` | add expression (input bar) |
| `e` | edit selected curve |
| `v` | toggle selected curve visibility |
| `d` | delete last curve |
| `Tab` / `Shift-Tab` | cycle selected curve |
| `Enter` | commit input |
| arrows | pan |
| `+` / `-` | zoom in / out |
| mouse scroll | zoom in / out |
| mouse hover / click | trace nearest curve point `(x, y)` |
| `g` | reset view |
| `h` | toggle help |
| `Esc` | clear trace → close help → quit |
| `q` / `Ctrl+C` | quit |

## Build and run

Requires a stable Rust toolchain.

```sh
cargo run            # run the TUI
cargo test           # core logic + headless render tests
cargo run --example dump -- all   # print every demo scenario
```

## License

MIT — see [LICENSE](LICENSE).
