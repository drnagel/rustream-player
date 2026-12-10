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
