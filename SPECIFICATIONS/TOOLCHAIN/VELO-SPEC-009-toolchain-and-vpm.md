# VELO-SPEC-009: Toolchain `velo`, Ejecutor `velo test`, Formateador `velo fmt` y Manifiesto VPM (`velo.toml`)

- **ID:** `VELO-SPEC-009`
- **Versión:** `0.1.0`
- **Estado:** `SPECIFIED`
- **Dependencias:** `VELO-SPEC-001`, `VELO-SPEC-002`, `VELO-SPEC-007`, `VELO-SPEC-008`

## 1. Manifiesto de Paquete (`velo.toml`)

Todo proyecto VELO declara su contrato raíz en `velo.toml`:

```toml
[package]
name = "my_app"
version = "0.1.0"
edition = "2026"
profile = "easy"

[build]
target = "wasm32-wasi"
entry = "src/main.velo"

[diagnostics]
deny_unused_result = false
deny_warnings = false

[dependencies]
```

### Invariantes de validación
1. `package.name`: obligatorio, patrón `[a-z][a-z0-9_-]*` (1..=64 caracteres).
2. `package.version`: obligatorio, SemVer estricto `MAJOR.MINOR.PATCH` (números enteros sin signo).
3. `package.profile`: uno de `easy`, `pro`, `systems` (por defecto `easy`).
4. `build.target`: `wasm32-wasi` (por defecto) o `native`.
5. `build.entry`: ruta relativa válida sin escapes `..` fuera del proyecto (por defecto `src/main.velo`).
6. Integridad criptográfica: VPM calcula hashes **SHA-256 (FIPS 180-4)** deterministas sobre los archivos fuente y artefactos de paquete.

## 2. Subcomandos de Proyecto (`velo new` y `velo init`)

- `velo new <name>`: crea un directorio nuevo `<name>/` con `velo.toml`, `src/main.velo`, `tests/basic_test.velo` y `.gitignore`. Falla si `<name>` no es válido o ya existe.
- `velo init`: inicializa `velo.toml` y `src/main.velo` en el directorio actual sin sobrescribir archivos existentes.

## 3. Ejecutor Nativo de Pruebas (`velo test`)

- Descubre toda función sin parámetros cuyo nombre comience con `test_` (p. ej. `fn test_decimal_addition() -> Unit` o `fn test_financial() -> Result<Unit, Error> effects [io.stdout]`).
- Compila y ejecuta cada prueba mediante el pipeline completo del compilador (incluyendo verificador de tipos, motor decimal, `velo-ownership` y `velo-effects`), aislando cada caso en ejecución independiente (sandbox WASI por defecto, o `--target native`).
- Una prueba pasa si termina con código `0` (`Ok(())` o `Unit` sin fallar `assert`); falla ante error de compilación, fallo de `assert`, `Err(...)` o trap de runtime.

## 4. Formateador Canónico (`velo fmt`)

- **Idempotencia estricta:** `format(format(source)) == format(source)` para todo código válido.
- **Preservación semántica absoluta:** Nunca altera comentarios (`//`, `/* ... */`), cadenas ni escalas de literales decimales (`0.100` permanece `0.100`).
- **Estilo canónico v0.1:** Indentación de 4 espacios por nivel de bloque `{ ... }`, espacios consistentes alrededor de operadores binarios y `:`, máximo una línea en blanco consecutiva y salto de línea final obligatorio.
- Modo `--check`: verifica conformidad sin modificar archivos (código de salida `0` si conforme, `1` si requiere formateo).
