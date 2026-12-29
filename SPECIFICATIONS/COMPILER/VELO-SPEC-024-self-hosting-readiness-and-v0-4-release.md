# VELO-SPEC-024: Prueba de Preparación para *Self-Hosting* (`v0.4.0`) y Cierre de Lanzamiento

- **ID:** `VELO-SPEC-024`
- **Versión:** `0.4.0`
- **Estado:** `VERIFIED`
- **Dependencias:** `VELO-ADR-008`, `VELO-SPEC-020`, `VELO-SPEC-021`, `VELO-SPEC-022`, `VELO-SPEC-023`

## 1. Propósito

Demostrar de forma ejecutable y reproducible que **`VELO v0.4.0`** dispone de todas las primitivas de lenguaje, memoria, E/S y seguridad necesarias para iniciar el compilador auto-hospedado (*self-hosting*) en `v0.5.0`, integrando M17–M20 en un mini-compilador/evaluador real escrito 100% en VELO puro y cerrando oficialmente el release **`v0.4.0`** con benchmarks reproducibles y documentación bilingüe (`EN` + `ES`).

## 2. Prueba Integrada de *Self-Hosting Readiness* (`examples/self_host_mini_compiler.velo`)

El programa de referencia escrito 100% en VELO puro implementa un pipeline real de compilación/evaluación:
1. **Lectura de fuente y verificación criptográfica (M17 + M19):**
   - Lee un archivo fuente de expresiones financieras desde disco vía `std::fs::read_to_string` bajo `--allow-fs` (con respaldo determinista cuando se ejecuta bajo *Default Deny* sin flags).
   - Calcula la huella SHA-256 FIPS 180-4 del código fuente con `std::hash::sha256_hex`.
2. **Análisis léxico sobre `Bytes`/`UInt8` (M17):**
   - Recorre el código byte a byte (`String::as_bytes`, `UInt8`) produciendo tokens tipados (`enum Token`: literales `Decimal`, identificadores, operadores `+`, `-`, `*`, paréntesis, `let`, `=`, `;`, `Eof`).
3. **Parser descendente recursivo con `Box<Expr>` y tabla de símbolos `HashSet<String>` / `HashMap<String, Decimal>` (M18):**
   - Construye un AST recursivo real `enum Expr { Lit(Decimal), Var(String), Neg(Box<Expr>), Add(Box<Expr>, Box<Expr>), Sub(Box<Expr>, Box<Expr>), Mul(Box<Expr>, Box<Expr>) }` respetando precedencia (`*` > `+`/`-`, `-` unario y paréntesis).
   - Registra símbolos declarados en `HashSet<String>` y evalúa variables en `HashMap<String, Decimal>`, rechazando errores léxicos/sintácticos/variables no definidas con `Result<T, Error>`.
4. **Evaluación decimal exacta y gestión de scratch `Arena` + `std::crypto` (M20):**
   - Evalúa el AST con aritmética decimal exacta de 128 bits (`0.1 + 0.2 == 0.3`, cero `Float64`), verifica la huella de salida con `ct_eq` y limpia el buffer scratch mediante `Arena::reset_zeroize()`.

## 3. Requisitos de Cierre `VELO v0.4.0`

- Versión del workspace (`Cargo.toml`) y CLI (`velo --version` / `velo doctor`) actualizada a **`0.4.0`** con ABI **`VELO_ABI_V0_4` (`0x00000400`)**.
- Benchmarks reproducibles ejecutados en `--release` con `python3 benchmarks/run_benchmarks.py` y documentados en `benchmarks/RESULTS.md` y `benchmarks/RESULTS.es.md`.
- Documentación bilingüe completa (`EN` + `ES`) sincronizada, ejemplos formateados con `velo fmt --check`, cero advertencias de `clippy -D warnings`, cero dependencias Rust de terceros y cero referencias a usuarios personales.

## 4. Criterios de Aceptación (`AT-28a..c`)

- `AT-28a`: Paridad bit-a-bit WASM vs LLVM Nativo (`O0`/`O1`) del mini-compilador en VELO puro leyendo un programa real desde disco con `--allow-fs`, verificando huella SHA-256, lexing sobre `Bytes`, AST recursivo `Box<Expr>`, evaluación exacta de decimales (`0.1 + 0.2`, precedencia, paréntesis, unario `-`, múltiples `let`) y limpieza `Arena::reset_zeroize()`.
- `AT-28b`: Detección determinista de errores de compilación dentro del mini-compilador VELO puro (variable no definida, paréntesis sin cerrar, token inválido) retornando `Err` en ambos backends sin crashes, más verificación de `velo --version` / `velo doctor` reportando `0.4.0` y `ABI v0.4.0 (0x00000400)`.
- `AT-28c`: `velo fmt --check` sobre `examples/self_host_mini_compiler.velo` y generación limpia de documentación API con `velo doc standard_library/core` cubriendo los 9 módulos estándar (`math`, `finance`, `text`, `hash`, `fs`, `io`, `env`, `process`, `crypto`).
