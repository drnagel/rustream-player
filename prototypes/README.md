# Rustream Player visual prototypes

Two prototypes with **the same design and the same sample data**, used to compare Slint and Tauri
before choosing the UI technology (Slint won). They have no real functionality: no core, no
addons and no playback.

| Folder | Technology |
|---|---|
| `slint-proto/` | Native Rust UI with Slint (`ui/app.slint`) |
| `tauri-proto/` | Rust window (Tauri) with an HTML/CSS/JS UI (`ui/`) |

## Running them

From this folder (it is a separate Cargo workspace):

```bash
cargo run -p rustream-slint-proto
cargo run -p rustream-tauri-proto
```

What to try: hover over the cards, click a movie (details), click a stream (simulated player),
move the mouse over the player to show the controls and drag the progress bar.

## Logo concepts (`logos-0.5/`)

Icon concepts made for 0.5.0 with Recraft V4.1 (vector), compared with the previous icon in
`comparison.png`. Concept 4 was chosen; `logo-4-variants.png` shows four refinements of it (A–D)
next to the original, also at 64 and 32 px. The original was kept: `rustream-icon.svg` is
`logo-4.svg` without the white background and framed with the macOS icon margin. The app's
icon (`packaging/icons/icon.svg`) adds a subtle light border to it.
