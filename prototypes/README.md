# Prototipos visuales de Rustream Player

Dos prototipos con **el mismo diseño y los mismos datos de ejemplo** para comparar Slint y Tauri.
No tienen funcionalidad real: no hay core, ni addons, ni reproducción.

| Carpeta | Tecnología |
|---|---|
| `slint-proto/` | Interfaz nativa en Rust con Slint (`ui/app.slint`) |
| `tauri-proto/` | Ventana en Rust (Tauri) con interfaz HTML/CSS/JS (`ui/`) |

## Cómo abrirlos

```bash
cargo run -p rustream-slint-proto
cargo run -p rustream-tauri-proto
```

Qué probar: pasar el mouse por las tarjetas, hacer clic en una película (detalle), clic en una fuente (reproductor simulado),
mover el mouse sobre el reproductor para ver los controles y arrastrar la barra de progreso.
