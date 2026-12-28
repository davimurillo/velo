# VELO — Lenguaje de Programación Universal

> 🌐 **Idioma / Language:** [English (`README.md`)](README.md) | **Español**
>
> **Estado:** **`v0.2.0` Verificado** (`M0–M11` `VERIFIED`) · **Licencia:** Dual `MIT OR Apache-2.0` ([`VELO-ADR-006`](SPECIFICATIONS/ADR/ADR-006-license-and-v0-2-abi.md))

**VELO** es un lenguaje de programación independiente, multipropósito, seguro en memoria y determinista con un **motor decimal financiero nativo de 128 bits en base 10** integrado directamente desde el compilador, su Representación Intermedia (`VELO IR`) y su runtime modular (`VELO_ABI_V0_2`).

---

## Capacidades Verificadas (`v0.2.0` — M0–M11)

- **Motor Decimal Financiero Nativo (`#![no_std]`, cero `Float64`):**
  - Literales decimales exactos por defecto (`0.1 + 0.2 == 0.3` en compilación y ejecución).
  - `Decimal` (38 dígitos base-10), `Decimal<P, S>`, los 6 modos de redondeo (`HALF_UP`, `HALF_EVEN`, `DOWN`, `UP`, `FLOOR`, `CEILING`), división explícita (`div_exact`, `div_round` — el operador `/` directo está prohibido sobre decimales), detección estricta de overflow y tipos financieros semánticos (`Money<C>`, `Rate<From, To>`, `Percentage` y `DynamicMoney` con verificación de moneda en runtime).
- **Tipos de Dominio y Pattern Matching Exhaustivo (`M7`, `M8`):**
  - `struct` nominales, bloques `impl` (`Self`, funciones asociadas, `self`, `&self`, `&mut self`), tuplas tipadas (`.0`, `.0.1` encadenado) y semántica de valor plana inline sin aliasing oculto.
  - `enum` algebraicos (ADTs con variantes unitarias y con múltiples payloads), `Option<T>` de primera clase (`Some`, `None`, `.is_some()`, `.is_none()`, `.unwrap()` con trap `AbiStatus::UnwrapNone`, `.unwrap_or()`), `match` exhaustivo (`E0310` si faltan casos, `W0102` en brazos inalcanzables) e igualdad UTF-8 exacta (`==` / `!=`) sobre `String`.
- **Módulos Multi-Archivo, Biblioteca Estándar y VPM Reproducible (`M9`):**
  - Sintaxis explícita `import` (selectiva `import std::math { abs_dec }`, calificada `import billing::tax` y con alias `import std::finance as fin`).
  - Detección estática de módulos faltantes (`E0204`), ciclos de importación (`E0205`) y visibilidad estricta `pub` (`E0206`).
  - `standard_library/core` escrito en VELO puro: [`std::math`](standard_library/core/math.velo) y [`std::finance`](standard_library/core/finance.velo).
  - Manifiesto `velo.toml` con SemVer + dependencias locales por ruta (`path`) y lockfile determinista `velo.lock` verificado con SHA-256 FIPS 180-4 (`velo lock [--check]`).
- **Colecciones Seguras, Bucles `for`, `String` Dinámico y Núcleo de Memoria (`M10`):**
  - `Vec<T>` dinámico (`[a, b, c]`, `Vec::<T>::new()`, `.push()`, `.pop()`, `.get()`, `.len()`, `.is_empty()`) con indexación verificada `v[i]` / `v[i] = x` que detiene determinísticamente con `AbiStatus::IndexOutOfBounds (9)`, semántica Move (`E0402`), mutabilidad estricta (`E0401`) y prevención de invalidación de iteradores (`E0403`).
  - Bucles `for i in start..end` (rango semiabierto con `break`/`continue`) y `for item in col` sobre colecciones.
  - `String` dinámico (`+` sin mover operandos, `.len()`, `.is_empty()`, `.contains()`), `Percentage` exacto, `DynamicMoney` con validación de divisa (`AbiStatus::CurrencyMismatch (6)`) y núcleo `#![no_std]` sin `unsafe` `velo-rt-memory` (`BumpArena` + crecimiento geométrico).
- **Seguridad de Memoria y Efectos *Default Deny*:**
  - Inmutabilidad por defecto (`let` vs `let mut`), cero conversiones numéricas implícitas (`E0302`), evaluación estricta izquierda-a-derecha, manejo obligatorio de `Result<T, E>` (`W0101` + propagación `?` + descarte explícito `discard(...)`).
  - Verificador de **Ownership & Borrowing sobre CFG (NLL)** (`E0402–E0404`) sobre primitivos, structs, enums, vectores, campos y métodos.
  - Analizador transitivo de **Efectos *Default Deny*** (`E0501–E0502`) a través de funciones, métodos y módulos, con perfiles (`easy`, `pro`, `systems`).
- **Interoperabilidad Universal Nivel 1 (`M11`, `VELO-SPEC-014`):**
  - Importaciones `extern "C" { ... }` y exportaciones sin mangling `pub extern "C" fn ...` con validación estricta de tipos en frontera FFI (`E0601`, `E0602`).
  - Efecto *Default Deny* `ffi.unsafe` verificado transitivamente (`E0501`) y restringido exclusivamente al perfil `--profile systems` (`E0502`).
  - Generador determinista de cabeceras C99/C++11 (`--emit-c-header`), salida de objeto nativo `.o` + `--link <archivo.c|o|a>`, y generador cero dependencias de bindings WebAssembly ES Module + TypeScript (`--emit-web-bindings` → `.mjs` + `.d.ts`).
- **Doble Backend Oficial con Paridad Bit-a-Bit:**
  - `wasm32-wasi` *(por defecto)*: binarios `.wasm` standalone de ~5.5 KB ejecutados en el sandbox *Default Deny* de Wasmtime, con exportación automática de `pub fn` / `pub extern "C" fn` e importaciones de host `"env"` para navegador y Node.js (ver [`examples/web/`](examples/web/index.html) y [`examples/interop/`](examples/interop/velo_exports.velo)).
  - `native` (`--target native`): LLVM IR enlazada estáticamente con `velo-rt-ffi` (`VELO_ABI_V0_2` `0x0000_0200` sobre `#![no_std]` `velo-rt-decimal`).
- **Cero dependencias externas de terceros** en los 24 crates del workspace Rust (`unsafe_code = "forbid"` en el compilador y núcleo del runtime; **87/87** pruebas en verde, 0 advertencias de Clippy).

---

## Índice de Documentación

| Documento | Español | English |
|---|---|---|
| Guía de Inicio Rápido y CLI | [`docs/GETTING_STARTED.es.md`](docs/GETTING_STARTED.es.md) | [`docs/GETTING_STARTED.md`](docs/GETTING_STARTED.md) |
| Recorrido del Lenguaje (`v0.2.0`) | [`docs/LANGUAGE_TOUR.es.md`](docs/LANGUAGE_TOUR.es.md) | [`docs/LANGUAGE_TOUR.md`](docs/LANGUAGE_TOUR.md) |
| Registro de Cambios (`v0.1.0` → `v0.2.0`) | [`CHANGELOG.es.md`](CHANGELOG.es.md) | [`CHANGELOG.md`](CHANGELOG.md) |
| Benchmarks Reproducibles | [`benchmarks/RESULTS.es.md`](benchmarks/RESULTS.es.md) | [`benchmarks/RESULTS.md`](benchmarks/RESULTS.md) |
| Registro Auditado de Especificaciones | [`SPECIFICATIONS/REGISTRY.md`](SPECIFICATIONS/REGISTRY.md) | [`SPECIFICATIONS/REGISTRY.md`](SPECIFICATIONS/REGISTRY.md) |

---

## Inicio Rápido

```zsh
# Compilar la CLI de VELO y el runtime FFI nativo
cargo build --bin velo && cargo build -p velo-rt-ffi
./target/debug/velo doctor

# Ejecutar los ejemplos de referencia verificados (sandbox Default-Deny WASM/WASI)
./target/debug/velo run examples/hello.velo
./target/debug/velo run examples/decimal_exact.velo
./target/debug/velo run examples/structs_and_impl.velo
./target/debug/velo run examples/enums_and_match.velo
./target/debug/velo run examples/stdlib_finance.velo
./target/debug/velo run examples/collections_and_for.velo

# Ejecutar los mismos programas en binario nativo vía LLVM
./target/debug/velo run --target native examples/structs_and_impl.velo
./target/debug/velo run --target native examples/enums_and_match.velo
./target/debug/velo run --target native examples/stdlib_finance.velo
./target/debug/velo run --target native examples/collections_and_for.velo

# Interoperabilidad Nivel 1 C-ABI y WebAssembly (`M11`)
./target/debug/velo run --target native --profile systems \
  --link examples/interop/c_helper.c examples/interop/c_calls.velo
./target/debug/velo build --target native --emit-c-header /tmp/velo_exports.h \
  examples/interop/velo_exports.velo -o /tmp/velo_exports.o
./target/debug/velo build --emit-web-bindings /tmp/velo_web \
  examples/interop/velo_exports.velo -o /tmp/velo_web/velo_exports.wasm
```

### Demo HTML + WebAssembly en el Navegador

Abre [`examples/web/index.html`](examples/web/index.html) directamente o sírvelo localmente por HTTP:

```zsh
python3 -m http.server 8080 --directory examples/web
# Abrir http://localhost:8080
```
