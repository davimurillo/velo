# VELO-SPEC-040: Distribución Binaria e Instalador (`install.sh`)

- **ID:** `VELO-SPEC-040`
- **Versión:** `0.8.0`
- **Estado:** `IMPLEMENTED`
- **Dependencias:** `VELO-SPEC-007`, `VELO-SPEC-009`

## 1. Propósito

Instalar VELO con un solo comando, sin Rust ni otras herramientas previas, y que `velo new`, `velo run` y `velo test` funcionen de inmediato.

## 2. Contrato

### 2.1 Paquete `velo-<target>.tar.gz`

| Ruta | Contenido |
|---|---|
| `bin/velo` | CLI |
| `lib/libvelo_rt_ffi.a` | Runtime para `--target native` |
| `libexec/wasmtime` | Ejecutor WASI, versión y SHA-256 fijados en `tools/release/package.sh` |
| `share/licenses/` | Licencias de VELO y de wasmtime |

Targets: `aarch64-apple-darwin`, `x86_64-apple-darwin`, `aarch64-unknown-linux-gnu`, `x86_64-unknown-linux-gnu`. musl y Windows no están soportados. `--target native` usa el `clang` del sistema, versión 15 o posterior (también busca `clang-<N>`).

`velo` busca `lib/` y `libexec/` junto a su propia instalación (resolviendo enlaces simbólicos) y les da prioridad sobre el sistema. En una compilación desde la fuente esas carpetas no existen y se mantiene la búsqueda anterior. `wasmtime` está en `libexec/` para no ocultar el del usuario en el `PATH`.

### 2.2 `install.sh`

- POSIX `sh`. Escribe solo en `VELO_HOME` (`~/.velo` por defecto), sin `sudo` y sin editar el perfil del shell.
- Verifica el SHA-256 contra `SHA256SUMS` y ejecuta `velo --version` **antes** de tocar una instalación existente. `SHA256SUMS` viene del mismo origen: detecta corrupción, no un origen comprometido.
- Variables: `VELO_VERSION`, `VELO_HOME`, `VELO_BASE_URL`.

### 2.3 Publicación (`.github/workflows/release.yml`)

- Un tag `vX.Y.Z` igual a la versión de `Cargo.toml` compila los cuatro targets, los prueba y publica la release con `SHA256SUMS`; si la release ya existe, le añade los archivos. Si falla un target, no se publica nada.
- Un PR que toque estos componentes compila y prueba los paquetes sin publicar.

## 3. Pruebas

`tools/release/smoke.sh` instala el paquete en un `HOME` limpio y un `PATH` del sistema, y comprueba: instalación y actualización, `velo doctor`, `new`, `run`, `test`, `run --target native`, y rechazo de un paquete alterado sin modificar la instalación.
