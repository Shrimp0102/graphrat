# graphrat

An extremely lightweight Desmos-style graphing calculator for the terminal.

> **Status: research stage (M0).** The scaffold renders axes, grid, and a
> demo curve (`y = sin(x)`) on a braille canvas. Real expression input lands
> in M1.
>
> The name `graphrat` is provisional (ratatui wordplay).

## Why

Desmos is excellent but heavy and browser-bound. graphrat aims to be the same
core idea — an expression list on the left, a graph on the right, instant
pan/zoom — as a single static binary that runs in any terminal, over SSH, on
a potato. Keyboard-only operation is a feature, not a limitation.

## Build and run

Requires a stable Rust toolchain.

```sh
cargo run            # run the TUI
cargo test           # core logic + headless render tests
```

## Keys (M0)

| Key | Action |
|---|---|
| arrows | pan |
| `+` / `-` | zoom in / out |
| `g` | reset view |
| `h` / `?` | toggle help |
| `q` / `Esc` / `Ctrl+C` | quit |

## License

MIT — see [LICENSE](LICENSE).