# Rustream Player

Reproductor multimedia de escritorio escrito en Rust, con interfaz nativa en [Slint](https://slint.dev) y reproducción con [mpv](https://mpv.io).
Es compatible con el protocolo de addons de Stremio: catálogos, metadatos, fuentes y subtítulos.

> **Estado:** en desarrollo temprano (Fase 6: pulido y releases). La interfaz muestra catálogos reales de los addons (inicio, búsqueda, detalle con temporadas y episodios), permite instalar addons como Torrentio pegando la URL de su manifest (o, en Windows y Linux, con los botones "Install" de los sitios si se activa en Ajustes), y reproduce con mpv dentro de la ventana las fuentes con URL directa (incluidas las de debrid) y los tráilers, con subtítulos de OpenSubtitles, elección de audio, "Seguir viendo" y siguiente episodio. Los torrents (por ejemplo, de Torrentio sin debrid) se reproducen con un servidor propio en Rust basado en librqbit. Ver [PLAN.md](PLAN.md).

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

Requiere Rust estable (1.85 o superior) y libmpv:

- **macOS:** `brew install mpv`
- **Linux:** `libmpv-dev libfontconfig1-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev`
- **Windows:** el paquete de desarrollo de libmpv (por ejemplo `mpv-dev-lgpl-x86_64` de [zhongfly/mpv-winbuild](https://github.com/zhongfly/mpv-winbuild)), con un `mpv.lib` generado para MSVC. Definir `MPV_LIB_DIR` con esa carpeta y agregarla al `PATH`. La CI muestra los pasos exactos.

```bash
cargo run -p rustream-app
```

Variables útiles para desarrollo:

| Variable | Qué hace |
|---|---|
| `RUSTREAM_OPEN=tipo/id[/video]` | Abre directamente un detalle, por ejemplo `series/tt0903747` o el episodio `series/tt0903747/tt0903747:1:1` |
| `RUSTREAM_INSTALL=url` | Instala uno o más addons (separados por espacios) y abre la pantalla de addons |
| `RUSTREAM_DATA_DIR=carpeta` | Usa otra carpeta de datos (perfil y addons), útil para pruebas |
| `RUSTREAM_SEARCH=texto` | Abre directamente una búsqueda |
| `RUSTREAM_PAGE=2` | Abre directamente el reproductor con un video de prueba (`7`: Descubrir) |
| `RUSTREAM_VIDEO` | URL o archivo para `RUSTREAM_PAGE=2` (por defecto, el tráiler de Sintel) |
| `RUSTREAM_AUTOPLAY=1` | Con `RUSTREAM_OPEN`, reproduce la primera fuente (sin contar tráilers) |
| `RUSTREAM_QUIT_AFTER=segundos` | Cierra la app después de esos segundos (para pruebas automáticas) |
| `RUSTREAM_LOG_FETCH=1` | Muestra cada pedido HTTP que hace el core |
| `RUSTREAM_LOG_CORE=1` | Muestra los eventos y el registro de stremio-core |
| `RUSTREAM_MPV_LOG=v` | Muestra el registro de mpv en la terminal |

Atajos del reproductor: espacio (pausa), ← / → (10 segundos), ↑ / ↓ (volumen), `m` (silencio), `z` / `x` (retraso de subtítulos), `n` (siguiente episodio), `f` o doble clic (pantalla completa), Esc (cierra el menú abierto, sale de pantalla completa o vuelve). Los botones laterales del mouse van atrás y adelante entre pantallas. En las listas, el botón del medio del mouse desplaza la página: apretado, o con un clic corto hasta el próximo clic. Los botones CC, nota musical y engranaje abren los menús de subtítulos, audio y velocidad. En el menú de subtítulos se elige el idioma y la variante, y se ajustan el retraso, el tamaño y la altura.

## Paquetes

- **macOS:** después de `cargo build --release -p rustream-app`, `python3 packaging/macos/bundle.py` arma `dist/Rustream Player.app` y un `.dmg` con libmpv incluido. La app no tiene firma de desarrollador: la primera vez hay que abrirla con clic derecho > Abrir.
- **Windows y Linux:** el workflow `release.yml` arma un instalador (Inno Setup), un zip portable y una AppImage al subir un tag `v*`.

## Licencia

[MIT](LICENSE).

- [`stremio-core`](https://github.com/Stremio/stremio-core) se usa como dependencia bajo su licencia MIT.
- La interfaz usa [Slint](https://slint.dev) bajo su licencia Royalty-free, que pide mostrar la atribución de Slint.
- Los torrents se bajan con [librqbit](https://github.com/ikatson/rqbit), bajo su licencia Apache-2.0.
- Rustream no está afiliado a Stremio ni respaldado por Stremio. "Stremio" es una marca de sus respectivos dueños.
- Rustream no aloja ni provee contenido: lo que se reproduce depende de los addons que instale cada usuario.

[![Made with Slint](https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-whitebg.png)](https://slint.dev)
