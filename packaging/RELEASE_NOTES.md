## Cómo instalar

| Sistema | Archivo |
|---|---|
| macOS con Apple Silicon (M1 o más nuevo) | `Rustream-Player-{{VERSION}}-macos-arm64.dmg` |
| macOS con Intel | `Rustream-Player-{{VERSION}}-macos-x86_64.dmg` |
| Windows 10/11 (instalador) | `Rustream-Player-{{VERSION}}-windows-x64-setup.exe` |
| Windows (portable, sin instalar) | `Rustream-Player-{{VERSION}}-windows-x64-portable.zip` |
| Linux x86_64 | `Rustream-Player-{{VERSION}}-linux-x86_64.AppImage` |

### macOS (macOS 15 Sequoia o más nuevo)

1. Abrí el `.dmg` y arrastrá **Rustream Player** a **Aplicaciones**.
2. La app no tiene firma de desarrollador de Apple, así que **la primera vez** macOS no la deja abrir con doble clic:
   - hacé **clic derecho (o Control + clic) sobre la app > Abrir** y confirmá con **Abrir**; o
   - si macOS dice que "no se puede abrir", andá a **Ajustes del Sistema > Privacidad y seguridad**, bajá hasta el aviso de Rustream Player y tocá **Abrir de todos modos**.
3. Desde la segunda vez se abre normalmente.

### Windows

- **Instalador:** ejecutá el `-setup.exe`. Si Windows SmartScreen muestra "Windows protegió su PC", tocá **Más información > Ejecutar de todas formas**. No pide permisos de administrador.
- **Portable:** descomprimí el `.zip` en una carpeta y abrí `rustream-player.exe`.

### Linux

```bash
chmod +x Rustream-Player-{{VERSION}}-linux-x86_64.AppImage
./Rustream-Player-{{VERSION}}-linux-x86_64.AppImage
```

Si no arranca, puede faltar FUSE 2 (en Ubuntu: `sudo apt install libfuse2t64`).

---

