# VELO-SPEC-022: E/S Real de Sistema (`std::fs`, `std::io`, `std::env`, `std::process`) y Entropía Criptográfica (`std::crypto`) bajo *Default Deny*

- **ID:** `VELO-SPEC-022`
- **Versión:** `0.4.0`
- **Estado:** `VERIFIED`
- **Dependencias:** `VELO-ADR-008`, `VELO-SPEC-008`, `VELO-SPEC-012`, `VELO-SPEC-013`, `VELO-SPEC-020`

## 1. Propósito

Dotar a VELO de entrada/salida real del sistema operativo y WASI —lectura y escritura de archivos, `stderr`/`stdin`, argumentos CLI, variables de entorno, terminación de procesos y generación criptográfica de bytes aleatorios (`CSPRNG`) para la futura capa poscuántica (`std::crypto::pqc`)— manteniendo en **ambos backends** (WebAssembly/WASI y LLVM Nativo) una política estricta **Default Deny** tanto en tiempo de compilación (`effects [...]`) como en tiempo de ejecución (`velo run`).

## 2. Modelo de Efectos en Compilación (*Default Deny*)

Toda operación de sistema o entropía exige declarar explícitamente el efecto correspondiente en la firma de la función (o su efecto padre jerárquico), verificado transitivamente por `velo-effects` (`E0501`):

| Operación / Módulo | Efecto requerido | Efecto padre válido |
|---|---|---|
| `std::fs::read_bytes`, `read_to_string`, `exists` | `fs.read` | `fs` |
| `std::fs::write_bytes`, `write_string` | `fs.write` | `fs` |
| `std::io::eprint` | `io.stderr` | `io` |
| `std::io::read_line` | `io.stdin` | `io` |
| `std::env::args`, `std::env::var` | `env.read` | `env` |
| `std::process::exit` | `process.exit` | `process` |
| `std::crypto::random_bytes` | `crypto.random` | `crypto` |
| `std::time::now`, `std::time::today` | `clock.read` | `clock` |

## 3. Política de Capacidades en Ejecución (`velo run` — *Default Deny*)

Por defecto, `velo run` ejecuta tanto módulos `wasm32-wasi` como binarios `--target native` en modo sandbox **Default Deny** sin acceso a archivos, entorno ni CSPRNG:

- **`--allow-fs <dir>` / `--allow-fs=<dir>`** *(repetible)*: concede acceso de lectura/escritura exclusivamente dentro de los directorios indicados (WASI `--dir <dir>::<dir>` y verificación canónica de prefijo en runtime nativo). Cualquier intento fuera de los directorios permitidos (incluyendo *path traversal* `..`) retorna `Err(Error(PermissionDenied = 14))`.
- **`--allow-env` / `--allow-env=<KEY>` / `--env <KEY=VAL>`**: concede acceso a variables de entorno y argumentos CLI (`std::env::args`, `std::env::var`). Sin este flag, retornan `Err(Error(PermissionDenied = 14))`. Las variables internas del sandbox (`__VELO_*`) nunca se exponen a código de usuario.
- **`--allow-random`**: concede acceso al CSPRNG del sistema operativo / WASI (`std::crypto::random_bytes`). Sin este flag, retorna `Err(Error(PermissionDenied = 14))`.
- **`--allow-clock`**: concede acceso al reloj del sistema (`std::time::now`, `today`; `VELO-SPEC-044`). Sin este flag, retornan `Err(Error(PermissionDenied = 14))`.
- **`-- <args...>`**: pasa argumentos de usuario al programa (`std::env::args()` retorna `argv[1..]`, idéntico entre WASM y Nativo).

Los binarios standalone compilados con `velo build` e invocados directamente por el operador heredan los permisos del sistema operativo o del host WASI, manteniendo todas las garantías estáticas de `effects [...]`.

## 4. Contratos de la Biblioteca Estándar (`standard_library/core`)

### 4.1 `std::fs` (`standard_library/core/fs.velo`)
- `pub fn read_bytes(path: String) -> Result<Bytes, Error> effects [fs.read]`
- `pub fn read_to_string(path: String) -> Result<String, Error> effects [fs.read]` — valida UTF-8 estricto RFC 3629 reutilizando `String::from_utf8` (`AbiStatus::InvalidUtf8 = 17`).
- `pub fn write_bytes(path: String, data: &[UInt8]) -> Result<Unit, Error> effects [fs.write]` — crea o trunca el archivo destino.
- `pub fn write_string(path: String, content: String) -> Result<Unit, Error> effects [fs.write]`
- `pub fn exists(path: String) -> Result<Bool, Error> effects [fs.read]` — retorna `Ok(true)` si existe, `Ok(false)` si `NotFound (13)`, o `Err(PermissionDenied = 14)` si el acceso está denegado.

### 4.2 `std::io` (`standard_library/core/io.velo`)
- `pub fn eprint(msg: String) -> Unit effects [io.stderr]` — escribe `msg` + `\n` en `fd = 2` (`stderr`).
- `pub fn read_line() -> Result<String, Error> effects [io.stdin]` — lee una línea desde `stdin` (`fd = 0`), elimina `\r\n` / `\n` final y valida UTF-8 estricto RFC 3629 (`InvalidUtf8 = 17`); retorna `Ok("")` en EOF.

### 4.3 `std::env` (`standard_library/core/env.velo`)
- `pub fn args() -> Result<Vec<String>, Error> effects [env.read]` — lista ordenada de argumentos de usuario (`argv[1..]`).
- `pub fn var(name: String) -> Result<String, Error> effects [env.read]` — retorna `Ok(val)`, `Err(NotFound = 13)` si no existe, o `Err(PermissionDenied = 14)` si falta `--allow-env`.

### 4.4 `std::process` (`standard_library/core/process.velo`)
- `pub fn exit(code: Int32) -> Unit effects [process.exit]` — finaliza el proceso inmediatamente con el código de salida `code`.

### 4.5 `std::crypto` (`standard_library/core/crypto.velo`)
- `pub fn random_bytes(len: Int64) -> Result<Bytes, Error> effects [crypto.random]` — obtiene `len` bytes de entropía criptográfica del SO/WASI (`wasi_snapshot_preview1::random_get` en WASM, `arc4random_buf` en macOS/BSD o `/dev/urandom` en Unix nativo; cero crates externos). Si `len < 0` o excede el límite de seguridad (64 MiB), retorna `Err(InvalidFormat = 5)`.

## 5. Importaciones WASI Modulares y Códigos `AbiStatus`

- Los módulos WebAssembly que **no** utilicen operaciones de `fs`/`stdin`/`env`/`crypto` **no** importan syscalls WASI adicionales, preservando compatibilidad total con entornos web/Node.js mínimos (`fd_write` + `proc_exit`).
- Códigos `VELO_ABI_V0_4` utilizados:
  - `AbiStatus::InvalidFormat = 5` (longitud negativa/inválida en `random_bytes`).
  - `AbiStatus::IoError = 8` (errores de E/S del SO/WASI).
  - `AbiStatus::NotFound = 13` (archivo o variable de entorno inexistente).
  - `AbiStatus::PermissionDenied = 14` (capacidad denegada por *Default Deny* o *path traversal*).
  - `AbiStatus::InvalidUtf8 = 17` (bytes no UTF-8 en `read_to_string` o `read_line`).

## 6. Criterios de Aceptación (`AT-26a..d`)

- `AT-26a`: Paridad bit-a-bit WASM vs LLVM Nativo (`O0`/`O1`) con `--allow-fs`, `--allow-env`, `--env` y `--`: `write_string`/`write_bytes`, `read_to_string`/`read_bytes`, `exists` (`true`/`false`), `NotFound (13)`, `InvalidUtf8 (17)` al leer bytes inválidos como texto, `eprint` en `stderr`, `read_line` desde `stdin`, `env::args()`, `env::var()` (existente y `NotFound (13)`), y `process::exit(code)`.
- `AT-26b`: Seguridad *Default Deny* verificada en ambos backends (WASM y LLVM Nativo) vía `velo run`: sin flags, `fs::*`, `env::*` y `crypto::random_bytes` retornan `PermissionDenied (14)`; intento de escape de directorio (`../` o ruta fuera de `--allow-fs`) retorna `PermissionDenied (14)`; variables internas `__VELO_*` no son visibles a `env::var`.
- `AT-26c`: Entropía CSPRNG real (`std::crypto::random_bytes`) con `--allow-random` en ambos backends: genera exactamente `N` bytes (incluyendo `0` y `32`), rechaza `len < 0` con `InvalidFormat (5)`, dos llamadas consecutivas de 32 bytes producen secuencias distintas (y `std::hash::sha256_bytes` sobre la salida produce digests válidos de 32 bytes) + `velo fmt --check` sobre los 5 nuevos módulos `std::*` y el ejemplo de referencia.
- `AT-26d`: Diagnósticos estáticos negativos `E0501` (directos y transitivos) al omitir `fs.read`, `fs.write`, `io.stderr`, `io.stdin`, `env.read`, `process.exit` o `crypto.random`, verificación de subsunción jerárquica (`fs`, `io`, `env`, `process`, `crypto`), y `W0101` al descartar los `Result` retornados.
