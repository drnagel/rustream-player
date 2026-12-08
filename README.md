# Rustream Player

Reproductor multimedia de escritorio escrito en Rust, con interfaz nativa en [Slint](https://slint.dev) y reproducción con [mpv](https://mpv.io).
Es compatible con el protocolo de addons de Stremio: catálogos, metadatos, fuentes y subtítulos.

> **Estado:** en desarrollo temprano (Fase 0). Por ahora la interfaz muestra datos de ejemplo. Ver [PLAN.md](PLAN.md).

## Características previstas

- Interfaz nativa y liviana para macOS, Windows y Linux
- Compatible con addons de Stremio (catálogos, fuentes, subtítulos)
- Reproducción con mpv integrada en la ventana
- Servidor de streaming de torrents propio, de código abierto, en Rust (`librqbit`)
- Sin telemetría y sin cuenta: todo se guarda en tu computadora

## Estructura

| Crate | Qué hace |
|---|---|
| `crates/rustream-app` | La app: ventana e interfaz Slint (binario `rustream-player`) |
| `crates/rustream-env` | Conecta [`stremio-core`](https://github.com/Stremio/stremio-core) con el escritorio: red, almacenamiento y tareas |
| `crates/rustream-player` | Integración con libmpv para dibujar el video dentro de la ventana |
| `crates/rustream-server` | Servidor de torrents local compatible con las rutas de Stremio |
| `prototypes/` | Prototipos visuales usados para elegir la tecnología de la interfaz |

## Compilar y ejecutar

Requiere Rust estable (1.85 o superior).

```bash
cargo run -p rustream-app
```

En Linux hacen falta además: `libfontconfig1-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev`.

## Licencia

[MIT](LICENSE).

- [`stremio-core`](https://github.com/Stremio/stremio-core) se usa como dependencia bajo su licencia MIT.
- La interfaz usa [Slint](https://slint.dev) bajo su licencia Royalty-free, que pide mostrar la atribución de Slint.
- Rustream no está afiliado a Stremio ni respaldado por Stremio. "Stremio" es una marca de sus respectivos dueños.
- Rustream no aloja ni provee contenido: lo que se reproduce depende de los addons que instale cada usuario.

[![Made with Slint](https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-whitebg.png)](https://slint.dev)
