# Firma del instalador de Windows con SignPath (gratis)

Sin firma, Windows SmartScreen avisa "Windows protegió su PC" al abrir el instalador.
[SignPath Foundation](https://signpath.org) firma gratis proyectos de código abierto con su
propio certificado. El workflow de release (`.github/workflows/release.yml`) ya tiene los pasos:
mientras no estén configurados, los paquetes salen sin firmar como hasta ahora.

## 1. Pedir el alta

1. Completar la solicitud en <https://signpath.org/apply> con el repositorio
   `drnagel/rustream-player`. Condiciones principales:
   - licencia de código abierto aprobada por la OSI (MIT, ya cumple);
   - el proyecto ya publicado y mantenido (hay releases desde 0.1.0);
   - los binarios se compilan en la CI desde el código del repositorio (ya es así);
   - una política de firma pública en el README (ver el punto 3);
   - cuenta de GitHub con verificación en dos pasos.
2. Esperar la aprobación: SignPath crea la organización y el proyecto.

## 2. Configurar el proyecto en SignPath

- **Project slug:** `rustream-player`.
- **Signing policy:** `release-signing` (con el certificado de SignPath Foundation).
- **Artifact configuration** con slug `exe`, que firma cualquier `.exe` del zip que sube GitHub:

  ```xml
  <?xml version="1.0" encoding="utf-8"?>
  <artifact-configuration xmlns="http://signpath.io/artifact-configuration/v1">
    <zip-file>
      <pe-file path="*.exe">
        <authenticode-sign />
      </pe-file>
    </zip-file>
  </artifact-configuration>
  ```

- Agregar el repositorio como **Trusted Build System** (GitHub.com) y crear un usuario de
  CI con un **API token**.

## 3. Política de firma en el README

SignPath pide un texto así en el README (en inglés):

> Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by
> [SignPath Foundation](https://signpath.org).
> Committers and reviewers: [drnagel](https://github.com/drnagel). Approvers: [drnagel](https://github.com/drnagel).
> This program will not transfer any information to other networked systems unless
> specifically requested by the user or the person installing or operating it.

(Rustream solo se conecta a los addons que instala el usuario, a los torrents que reproduce y a
GitHub para buscar actualizaciones; conviene aclararlo.)

## 4. Activarlo en GitHub

En **Settings > Secrets and variables > Actions** del repositorio:

| Tipo | Nombre | Valor |
|---|---|---|
| Secret | `SIGNPATH_API_TOKEN` | el token del usuario de CI |
| Variable | `SIGNPATH_ORGANIZATION_ID` | el ID de la organización en SignPath |
| Variable (opcional) | `SIGNPATH_PROJECT_SLUG` | si no es `rustream-player` |
| Variable (opcional) | `SIGNPATH_POLICY_SLUG` | si no es `release-signing` |
| Variable (opcional) | `SIGNPATH_ARTIFACT_CONFIG` | si no es `exe` |

Con `SIGNPATH_ORGANIZATION_ID` definida, el próximo tag firma `rustream-player.exe` (antes de
armar el zip y el instalador) y después el instalador. Cada pedido de firma puede requerir la
aprobación manual en SignPath, según la política.
