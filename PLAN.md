# Plan de Rustream Player

Objetivo del MVP: una app de escritorio en Rust + Slint para macOS y Windows (y Linux) que muestra catálogos de addons, lista las fuentes de cada título y reproduce con mpv: enlaces HTTP, debrid y torrents mediante un servidor propio.

## Simplificación clave: no hace falta hacer un fork de stremio-core al principio

`stremio-core` delega todo lo que depende de la plataforma en un trait `Env` (`src/runtime/env.rs`) con pocas funciones: `fetch`, `get_storage`/`set_storage`, `exec_concurrent`/`exec_sequential`, `now`, `log`, `client_info` y `flush_analytics`. Si lo implementamos nosotros:

- **Telemetría:** `flush_analytics` no hace nada, así que no sale nada hacia Stremio.
- **Nube:** si nunca se inicia sesión con una cuenta de Stremio, no se sincroniza nada con `api.strem.io`; todo queda en el almacenamiento local que implementamos.

Entonces se usa `stremio-core` como dependencia fijada a un commit, sin modificarla. Solo se hace el fork si más adelante hay que cambiar algo adentro.

## Estructura del repositorio

```
Rustream/
├── Cargo.toml              workspace
├── crates/
│   ├── rustream-app/       la app: interfaz Slint, ventana, reproductor
│   ├── rustream-env/       implementación del Env de stremio-core (red, almacenamiento, tareas)
│   ├── rustream-player/    integración con libmpv (render OpenGL dentro de Slint)
│   └── rustream-server/    servidor de torrents con librqbit, compatible con las rutas de Stremio
├── prototypes/             prototipos visuales (referencia)
└── .github/workflows/      CI: macOS, Windows, Linux
```

El servidor de torrents corre **dentro del mismo proceso** que la app (en un hilo de tokio, escuchando solo en 127.0.0.1). No hay un segundo programa que instalar ni que mantener vivo.

## Fases

### Fase 0: Base del proyecto (1–2 días) ✅ completada
- Repositorio git y repositorio en GitHub (privado o público, a decidir).
- Workspace con los cuatro crates vacíos que compilan.
- CI con GitHub Actions en macOS, Windows y Linux: compilar, `clippy` y tests.
- **Listo cuando:** cada cambio subido compila en las tres plataformas.

### Fase 1: Prueba técnica de video (2–4 días), lo más riesgoso primero 🟡 funciona en macOS; falta confirmar Windows
- Ventana Slint mínima que reproduce un archivo o una URL de prueba con libmpv, dibujado con OpenGL dentro de la ventana y con un botón de Slint encima.
- Probarla en Mac y en Windows (al menos en la CI, e idealmente en una PC o en Parallels).
- **Listo cuando:** se ve video fluido con controles superpuestos en las dos plataformas. Si falla, se decide un plan B (ventana de mpv aparte) antes de construir todo lo demás.

### Fase 2: Core conectado (1–2 semanas) ✅ completada
- `rustream-env`: `fetch` con `reqwest`, almacenamiento en archivos JSON en la carpeta de datos de cada sistema y tareas con `tokio`.
- Puente entre el `Runtime` de stremio-core y Slint: las acciones de la interfaz llegan al core y los cambios de estado vuelven a la pantalla.
- Carga y caché de pósters (descarga asíncrona y caché en disco).
- Pantallas reales: inicio con catálogos de Cinemeta, detalle de película o serie (con temporadas y episodios) y búsqueda.
- **Listo cuando:** el prototipo visual muestra contenido real en lugar de las películas inventadas.
- Resultado: inicio con los catálogos de Cinemeta y un destacado, búsqueda, detalle con temporadas, episodios y fuentes. Las fuentes con URL directa y los tráilers de YouTube (vía `yt-dlp`) se reproducen en mpv; las de torrent quedan marcadas hasta la Fase 5. Los datos se guardan en la carpeta de datos del sistema (`Rustream/`) y las imágenes en la caché (`Rustream/images`).
- Pendiente para más adelante: quitar de los addons por defecto los que dependen de servidores de Stremio (WatchHub legacy, el addon local en `127.0.0.1:11470`, que va a responder nuestro servidor de la Fase 5).

### Fase 3: Addons (1 semana) ✅ completada (en macOS el esquema queda para la Fase 6)
- Instalar un addon pegando la URL del manifest; listar, ordenar y desinstalar.
- Esquema de URL para los botones "Install" de los sitios de addons (`stremio://` opcional; macOS: `Info.plist`; Windows: registro; Linux: `xdg-mime`).
- Lista de fuentes en el detalle, agrupadas por addon y calidad.
- **Listo cuando:** se instalan Torrentio, Comet y OpenSubtitles y sus fuentes aparecen en el detalle.
- Resultado: pantalla de Addons para instalar pegando la URL (acepta `stremio://` y agrega `/manifest.json` si falta), ordenar, desinstalar y abrir la página de configuración. Si un addon exige configuración antes de instalarse, se avisa. Las fuentes del detalle se agrupan por addon, se ordenan por calidad y se filtran (4K, 1080p, 720p, SD). Probado con Torrentio y Comet; OpenSubtitles v3 viene instalado.
- stremio-core no tiene una acción para ordenar: se desinstalan y reinstalan los addons del usuario en el orden nuevo (los del sistema quedan primero).
- Enlaces de los botones "Install": opción en Ajustes (desactivada por defecto) para que `stremio://` abra Rustream. En Windows se registra en `HKCU\Software\Classes\stremio` y en Linux con un `.desktop` y `xdg-mime`; se guarda el programa anterior y se restaura al desactivarla. El enlace nunca instala solo: abre la pantalla de Addons con la URL para confirmar. `rustream://` también se acepta (lo registran los instaladores de la Fase 6).
- Instancia única: si Rustream ya está abierto, la nueva instancia le pasa el enlace por `127.0.0.1:11471` y se cierra.
- Pendiente para la Fase 6 (macOS): registrar los esquemas en el `Info.plist` del `.app` y recibir el evento de Apple "abrir URL" (winit no lo expone).

### Fase 4: Reproductor completo (2–3 semanas) ✅ completada (falta probar debrid con una cuenta)
- Controles: pausa, salto, volumen, pantalla completa y atajos de teclado.
- Pistas de audio y subtítulos, incluidos los de OpenSubtitles.
- Guardar el progreso en la biblioteca para que funcione "Seguir viendo" y siguiente episodio.
- **Listo cuando:** se miran de punta a punta streams HTTP y debrid (NoTorrent, Comet).
- **Estado (2026-12-08):** hecha. Controles con atajos, menús de subtítulos (pistas del archivo y de los addons, como OpenSubtitles), audio y velocidad, volumen, progreso guardado en la biblioteca local, fila "Seguir viendo" con barra de progreso, retomar donde quedó y pasar al siguiente episodio. Probado de punta a punta con streams HTTP (addon de prueba local). Falta probar debrid con una cuenta real: Comet devuelve 403 si no está configurado con una.

### Fase 5: Servidor de torrents (1–2 semanas) ✅ completada (falta probarlo con Torrentio de punta a punta)
- `rustream-server` con `librqbit`: rutas `/{infoHash}/{fileIdx}` (con soporte de rangos), `stats.json` y `settings`, compatibles con lo que espera stremio-core.
- Límite de caché en disco y cierre de torrents inactivos.
- **Listo cuando:** Torrentio funciona sin debrid.
- **Estado (2026-12-08):** hecha. `rustream-server` arranca con la app en `127.0.0.1:11470` (desde la Fase 7, en el 11570; si el puerto está ocupado usa uno libre) y sirve `/{infoHash}/{fileIdx}` con rangos (`-1` elige el archivo más grande; acepta `tr` y `f`), `stats.json` y `settings`. Baja solo el archivo que se reproduce; cierra el torrent 3 minutos después de la última reproducción y recorta la caché (10 GB, en la carpeta de caché del sistema) borrando lo más viejo. Mientras carga, el reproductor muestra peers, velocidad y avance. Probado de punta a punta en la app con el torrent libre de Sintel, con las mismas URL que arma Torrentio (infoHash, fileIdx y trackers). Pendiente para la Fase 6: tamaño de caché y tiempo de cierre configurables en Ajustes.
- **Arreglos después de probar con Torrentio (2026-12-08):** Torrentio no manda trackers y la DHT de librqbit se caía en macOS, así que no arrancaba ningún torrent. Se parcheó `librqbit-dht` (`vendor/`), se agregaron trackers públicos por defecto, se cortan las conexiones viejas de mpv (que retenían permisos de disco y trababan el torrent) y el reproductor muestra un error si no puede abrir la fuente.

### Fase 6: Pulido y releases (continuo) 🟡 en curso
- Biblioteca, ajustes, pantalla de addons y estados de carga y error.
- Empaquetado: `.dmg` para macOS, instalador `.msi` o `.exe` para Windows y AppImage para Linux, generados por la CI al crear un tag.
- Firma de código y actualización automática, cuando haga falta.
- **Primera tanda (2026-12-09):**
  - Biblioteca: pantalla con grilla y filtro (todo, películas, series) y botón "Mi biblioteca" en el detalle (`AddToLibrary` / `RemoveFromLibrary` del core). Los títulos vistos sin agregarlos quedan como temporales y solo aparecen en "Seguir viendo".
  - Ajustes: tamaño de la caché de torrents (5, 10, 20 o 50 GB) y tiempo de cierre de torrents inactivos (1, 3, 10 o 30 min), en `rustream-settings.json`; se aplican al volver a abrir la app.
  - macOS: `packaging/macos/bundle.py` arma `Rustream Player.app` (libmpv y sus 50 dependencias de Homebrew copiadas a `Contents/Frameworks`, firma local "ad-hoc") y el `.dmg`. El `Info.plist` declara `rustream://` y `stremio://` (este con rango "Alternate"); los enlaces llegan con el evento de Apple "abrir URL" (`src/macos.rs`), con la app abierta o cerrada (probado). La opción de `stremio://` en Ajustes usa Launch Services y guarda el programa anterior. La app agrega las carpetas de Homebrew al `PATH` para que mpv encuentre `yt-dlp`.
  - Windows: instalador con Inno Setup (`packaging/windows/rustream.iss`, registra `rustream://`) más un zip portable. Linux: AppImage con linuxdeploy (`packaging/linux`).
  - `.github/workflows/release.yml`: con un tag `v*` arma los paquetes en las tres plataformas y crea un release en borrador; con `workflow_dispatch` solo arma los paquetes.
- **Segunda tanda (2026-12-09):**
  - Ícono nuevo, verde azulado a azul con ondas de "stream" (el naranja con ▶ se parecía a YouTube), generado con `packaging/icons/make_icon.py`. Se usa también en la barra lateral y, en Windows, dentro del `.exe` (`winresource`).
  - Addons por defecto: se quitan WatchHub (legacy), YouTube (canales de `v3-channels.strem.io`, la interfaz no muestra canales) y Archivos locales (`127.0.0.1:11470/local-addon`, que respondía el servidor de Stremio). En los perfiles ya guardados se quitan una sola vez (clave `rustream_addons_cleanup`); después se pueden volver a instalar a mano.
  - Pantalla Descubrir con `CatalogWithFilters` del core: tipo (películas o series), catálogo, género y "Cargar más".
  - Workflow de release probado en GitHub (2026-12-09, a mano, sin release): genera el `.dmg` (43 MB, firma local válida), el instalador de Windows (41 MB), el zip portable (55 MB) y la AppImage (105 MB).
- **Tercera tanda, para 0.2.0 (2026-12-09):**
  - Acciones de GitHub con Node 24 (`checkout@v7`, `upload-artifact@v7`, `download-artifact@v8`, `action-gh-release@v3`; `ilammy/msvc-dev-cmd` todavía declara Node 20 y se fuerza con `FORCE_JAVASCRIPT_ACTIONS_TO_NODE24`).
  - `.dmg` para Mac Intel (`macos-15-intel`) además del de Apple Silicon. Los dos se arman en macOS 15, así sirven desde Sequoia (antes pedían macOS 26); `bundle.py` calcula el `LSMinimumSystemVersion` con las bibliotecas copiadas.
  - Notas de "Cómo instalar" en cada release (`packaging/RELEASE_NOTES.md`, con `{{VERSION}}`), antes de las notas automáticas.
  - Firma de Windows con SignPath Foundation (gratis para código abierto): los pasos ya están en `release.yml` y se activan con la variable `SIGNPATH_ORGANIZATION_ID` y el secreto `SIGNPATH_API_TOKEN`. Falta pedir el alta (guía en `packaging/windows/SIGNING.md`).
  - Actualizaciones (`updates.rs`): 15 s después de abrir, busca en GitHub el último release (se puede apagar). Si hay uno nuevo, aviso arriba con "Actualizar": baja el paquete, verifica el SHA-256 y en macOS reemplaza el `.app`, en Windows (instalado) ejecuta el instalador en silencio y en Linux reemplaza la AppImage; después vuelve a abrir la app. La versión portable y las demás abren la página del release. Probado en macOS con un release falso local.
- Pendiente: probar el instalador de Windows y la AppImage en una PC real; pedir el alta en SignPath; firma de desarrollador y notarización en macOS (descartada por ahora: cuesta 99 USD por año).

### Fase 7: Pulido visual y funcional (en curso)
- **Fuentes del detalle (2026-12-09):** cada fila muestra la calidad grande, el archivo, etiquetas (HDR, Dolby Vision, HEVC, REMUX, BluRay, WEB, CAM), tamaño, seeders, origen e idiomas (de las banderas), y "Instantáneo" si está en la caché de un servicio debrid. Dentro de cada addon se ordenan por calidad, instantáneas, seeders y tamaño.
- **Subtítulos (2026-12-09):** menú con idiomas a la izquierda (el preferido, español e inglés primero, con la cantidad) y variantes a la derecha (del archivo y de los addons, en un solo lugar); abajo, retraso (pasos de 0,1 s, también con `z` / `x`), tamaño y altura. Se recuerdan el idioma (se carga solo en el próximo video), el tamaño y la altura. Probado con *Night of the Living Dead* (dominio público) y OpenSubtitles.
- **Navegación y colores (2026-12-09):** en una serie, al elegir un episodio las fuentes reemplazan a la lista (con flecha para volver); desplazamiento con el botón del medio (apretado o clic corto); Escape primero sale de pantalla completa; paleta nueva con el verde azulado y azul del ícono.
- **Convivir con Stremio (2026-12-09):** el servidor de torrents pasa al puerto 11570; con el 11470 Stremio no podía arrancar su servidor si Rustream estaba abierto.
- **Nombres bajo los pósters (2026-12-09):** las filas y grillas muestran el título debajo de cada póster (`PosterCard`); el encabezado del detalle usa el póster solo (`PosterArt`).
- **Seguir viendo y botones del mouse (2026-12-09):** las tarjetas de Seguir viendo tienen ✕ (quitar), ▶ (retomar con la última fuente) y un menú ⋮ con Reproducir, Detalles y Quitar. Los botones laterales del mouse van atrás y adelante entre pantallas.
- **Fuentes y episodios más legibles (2026-12-09):** las fuentes van en columnas alineadas (calidad con color, archivo, etiquetas, idiomas, tamaño, semillas con color según cantidad, origen) y se pueden ordenar por semillas o tamaño. Los episodios muestran miniatura, nombre más grande y el resumen en dos líneas.
- **Menú de subtítulos compacto (2026-12-09):** sin listas para recorrer: interruptor, idioma y subtítulo con flechas ("Subtítulo 3 · 3 / 19"), aviso "Cargando…" mientras baja, "Restablecer" para tamaño, altura y retraso, y atajos `j` / `v`.
- **Para 0.2.0 (2026-12-09):**
  - Pantalla "Acerca de" (desde Ajustes): versión, actualizaciones, atribución de Slint con el widget `AboutSlint` (lo pide su licencia) y licencias de terceros con enlaces.
  - Subtítulos: suben solos mientras se ven los controles (para que la barra no los tape) y tienen color (blanco, amarillo, celeste, verde, gris) y fondo (contorno, sombra, caja translúcida, caja negra), que se recuerdan. Valen para los subtítulos de texto; los ASS conservan su estilo.
  - Enviar a Chromecast (`cast.rs`, `playback_cast.rs`): botón en el reproductor que busca dispositivos en la red (mDNS) y manda lo que se está viendo al receptor estándar de Google. Los torrents se comparten en la red local mientras se transmite (`rustream-server/src/lan.rs`, con una clave al azar en la URL); los enlaces directos van tal cual. Play, pausa, saltos y volumen manejan el Chromecast; al dejar de transmitir sigue en la computadora desde ese punto. El subtítulo de un addon se envía convertido a WebVTT. Probado con un receptor simulado; falta con un Chromecast real.
- Pendiente de Chromecast: probar con un equipo real; enviar subtítulos que vienen dentro del archivo; no hay transcodificación, así que HEVC, MKV o audio DTS pueden no andar según el modelo.

**Estimación total hasta el MVP:** unas 8 a 12 semanas de trabajo, según la dedicación.

### Fase 8: RustreamTV (Android TV / Google TV) ⏸️ pendiente, no arrancada

**Estado (2026-12-09):** en pausa. El equipo de referencia (Onn de 1,5 GB de RAM y 8 GB) ya está comprado y llega en estos días. No arrancar sin que el usuario lo pida.

Versión para tele, manejada con el control remoto. Equipo de referencia (2026-12-09): **Onn Full HD Streaming Stick (3ª generación), con Google TV**. Procesador de 4 núcleos Cortex-A35 con GPU Mali-G31 MP2 (lo que suele corresponder a un Amlogic S805X2), 1,5 GB de RAM, 8 GB de almacenamiento, salida Full HD (1080p), Wi-Fi de 2,4 y 5 GHz, Bluetooth, control remoto por voz y Chromecast integrado. La publicación dice "versión del sistema: 10"; a confirmar en el equipo (estos sticks suelen venir con Android TV 12). Confirmar también qué decodifica por hardware (HEVC, 10 bits, AV1). Apuntar a Android 7 (API 24) o más nuevo. La caja dice "US Compatible Only": afecta a funciones regionales de Google TV, no a instalar un APK a mano.

**Qué se reutiliza (Rust, compila para Android):**
- `stremio-core` y `rustream-env`: addons, catálogos, biblioteca, progreso, Seguir viendo y subtítulos de addons. Stremio usa el mismo núcleo en Android, así que funciona en esa plataforma.
- `rustream-server` (librqbit): torrents por HTTP en `127.0.0.1`.
- `streams.rs` (fuentes), ajustes, tabla de idiomas y lógica de subtítulos.

**Qué es nuevo:**
- Interfaz para tele, de lejos y con el control remoto: foco visible que se mueve con las flechas, botones grandes, sin hover ni mouse. Propuesta: Kotlin + Compose for TV, que trae la navegación con el control resuelta.
- Reproductor: ExoPlayer/Media3, que usa el decodificador de hardware del equipo (mejor en sticks modestos). Alternativa: libmpv para Android, que da más formatos de subtítulos pero cuesta más integrarlo.
- Puente entre Kotlin y Rust por JNI (con `uniffi` o a mano): el modelo del core manda el estado y la interfaz manda acciones, igual que hoy `bridge.rs`.
- Opción a evaluar: Slint en Android, para no salir de Rust. Tiene menos rodaje en tele y habría que programar la navegación con flechas y la integración del video.

**Restricciones del equipo (a confirmar):**
- 1,5 GB de RAM: la app tiene que ser liviana (pocas imágenes en memoria, pósters chicos, sin animaciones pesadas).
- Poca RAM y poco almacenamiento. **Caché de torrents (pedido del usuario, 2026-12-09):** de 4 a 5 GB (configurable dentro de ese rango según el espacio libre real, sin pasar el 60 % de lo disponible), que mientras se ve vaya borrando lo más viejo para poder seguir (lo que ya se reprodujo del mismo archivo y los torrents anteriores), y que se vacíe al salir. En Android "al salir" no es confiable (el sistema mata la app), así que se vacía también al abrir y cuando la app pasa a segundo plano por un rato. Los archivos enormes y los 4K no tienen sentido en un equipo Full HD: filtrar o avisar.
- Debrid y enlaces directos andan sin esas limitaciones.

**Distribución:** APK instalado a mano (con la app Downloader o por `adb`). La Play Store queda para más adelante: las apps con torrents tienen más trabas en la revisión. Agregar el APK al release de GitHub (job de Android en `release.yml`).

**Pasos propuestos:**
1. Prueba mínima en el emulador de Android TV: el núcleo en Rust por JNI, listar un catálogo, abrir un título y reproducir una fuente directa con el control remoto.
2. Probar en el stick real: rendimiento, memoria y decodificación.
3. Pantallas: Inicio con filas, detalle con episodios y fuentes, búsqueda (teclado en pantalla o voz), biblioteca, addons y ajustes.
4. Reproductor completo: subtítulos (con el menú de flechas, que se lleva bien con el control), audio, progreso y siguiente episodio.
5. Torrents con caché limitada.
6. Ícono y banner de Android TV, empaquetado y CI.

## Decisiones pendientes

1. **GitHub:** ¿repositorio privado o público?
2. **Licencia del código propio:** MIT (libre) o GPL (obliga a compartir los cambios). Con stremio-core (MIT) más código propio, se puede elegir cualquiera.
3. **Cuenta de Stremio:** el plan asume que no hay inicio de sesión (todo local). Más adelante se podría agregar una sincronización propia opcional.

## Riesgos

- **Video dentro de Slint con OpenGL:** es lo más técnico; por eso es la Fase 1.
- **Cambios en stremio-core:** la fijamos a un commit y la actualizamos a mano cuando convenga.
- **Drivers de OpenGL viejos en Windows:** plan B con una ventana de mpv aparte.
