<p align="center">
  <img src="assets/velo-logo.jpg" alt="Logo del Lenguaje de Programación VELO" width="200" />
</p>

# Guía de Inicio Rápido — VELO (*Lenguaje Versátil de Ingeniería y Operaciones*, `v0.7.0`)

> 🌐 **Idioma / Language:** [English (`GETTING_STARTED.md`)](GETTING_STARTED.md) | **Español**

---

## 1. Instalación

```sh
curl -fsSL https://raw.githubusercontent.com/davimurillo/velo/main/install.sh | sh
export PATH="$HOME/.velo/bin:$PATH"
velo doctor
```

El instalador incluye el ejecutor WebAssembly/WASI y el runtime nativo. En los ejemplos siguientes, usa `velo` donde diga `./target/debug/velo` o `../target/debug/velo`.

### Compilar desde la fuente

- **Compilar el toolchain desde fuente:** Rust estable (`rustc` / `cargo`, fijado en [`rust-toolchain.toml`](../rust-toolchain.toml)).
- **Backend de ejecución por defecto (sandbox WebAssembly/WASI):** `wasmtime`.
- **Backend nativo LLVM (`--target native`):** `clang` (LLVM) y la biblioteca estática `velo-rt-ffi` (`cargo build -p velo-rt-ffi`).

Verifica tu entorno local en cualquier momento con:

```zsh
cargo build --bin velo && cargo build -p velo-rt-ffi
./target/debug/velo doctor
```

ABI esperada reportada por `velo doctor`: **`v0.4.0` (`0x00000400`)**.

---

## 2. Crear, Verificar, Ejecutar, Probar, Formatear y Bloquear un Proyecto VELO

```zsh
./target/debug/velo new mi_app
cd mi_app

# Verificar tipos, decimales, ownership CFG y efectos Default Deny
../target/debug/velo check

# Ejecutar en el sandbox WebAssembly/WASI (Default Deny)
../target/debug/velo run

# Descubrir y ejecutar pruebas nativas `fn test_*()` (Default Deny; soporta `--seed`, `--filter`, `--mock-fs`, `--mock-fs-file`, `--mock-random`, `--mock-all`)
../target/debug/velo test
../target/debug/velo test --seed 2026 --mock-all --filter prop

# Formatear código canónicamente (o validar en CI con `--check`)
../target/debug/velo fmt --check

# Generar y verificar el lockfile determinista `velo.lock` (SHA-256 FIPS 180-4)
../target/debug/velo lock
../target/debug/velo lock --check

# Generar documentación API en Markdown desde comentarios `///` y declaraciones `pub`
../target/debug/velo doc src -o docs_api.md

# Iniciar el servidor oficial LSP 3.17 para VS Code / Neovim / Zed / Helix (ver editors/README.es.md)
../target/debug/velo lsp
```

---

## 3. Módulos Multi-Archivo, Biblioteca Estándar y Dependencias Locales

VELO resuelve sentencias `import` automáticamente entre `standard_library/core`, archivos locales bajo `src/` y dependencias locales `path` declaradas en `velo.toml`:

```toml
# velo.toml
[package]
name = "invoice_app"
version = "0.2.0"
profile = "easy"

[build]
target = "wasm32-wasi"
entry = "src/main.velo"

[dependencies]
fx_kit = { path = "../fx_kit" }
```

```velo
import std::math { abs_dec, clamp_dec }
import std::finance as fin
import fx_kit { usd_to_pen }
```

- Toda declaración es **privada por defecto**; marca ítems con `pub` para exportarlos entre módulos (`E0206` rechaza acceso a privados, `E0205` detecta ciclos, `E0204` reporta módulos inexistentes).

---

## 4. Compilación Nativa con LLVM (`--target native`)

```zsh
# Compilar y ejecutar en modo nativo (arm64 Mach-O en Apple Silicon)
./target/debug/velo run --target native examples/structs_and_impl.velo
./target/debug/velo run --target native examples/enums_and_match.velo
./target/debug/velo run --target native examples/stdlib_finance.velo
./target/debug/velo run --target native examples/collections_and_for.velo
./target/debug/velo run --target native examples/generics_and_traits.velo
./target/debug/velo run --target native examples/closures_and_slices.velo
./target/debug/velo run --target native examples/hashmap_and_text.velo
./target/debug/velo run --target native examples/structured_concurrency.velo
./target/debug/velo run --target native examples/bytes_and_sha256.velo
./target/debug/velo run --target native examples/box_slices_and_hashset.velo
./target/debug/velo run --target native --allow-fs /tmp --env VELO_APP=vault --allow-random \
  examples/os_io_and_csprng.velo -- /tmp/velo_m19_demo.txt
./target/debug/velo run --target native --profile systems examples/systems_arena_and_crypto.velo
./target/debug/velo run --target native examples/self_host_mini_compiler.velo
./target/debug/velo run --target native --allow-random examples/pqc_ml_kem_768.velo
./target/debug/velo run --target native --allow-random examples/pqc_sealed_envelope.velo
./target/debug/velo run --target native --allow-random examples/pqc_ml_dsa_65.velo
./target/debug/velo run --target native --allow-fs /tmp --env VELO_VAULT=1 --allow-random \
  examples/pqc_financial_vault.velo -- /tmp/velo_vault.vpq
./target/debug/velo test --target native --mock-all --seed 2026 examples/property_testing_financial.velo
./target/debug/velo run --target native --allow-fs . --allow-env veloc/src/main.velo -- parse --ast veloc/src/parser.velo
./target/debug/velo run --target native --allow-fs . --allow-env veloc/src/main.velo -- check veloc/src/main.velo
./target/debug/velo run --target native --allow-fs . --allow-env veloc/src/main.velo -- check veloc/src/checker.velo

# Etapa 2 y Etapa 3 (`VELO-SPEC-033`, `VELO-SPEC-034`, `VELO-SPEC-035`, `VELO-SPEC-036`): inspeccionar VELO IR, compilar `.wasm` directamente (incluyendo `--profile systems` y concurrencia estructurada) y ejecutar bootstrap *fixed-point* (`veloc2.wasm == veloc3.wasm`)
./target/debug/velo run --allow-fs . --allow-env veloc/src/main.velo -- emit-ir examples/decimal_exact.velo
./target/debug/velo run --allow-fs . --allow-fs /tmp --allow-env veloc/src/main.velo -- build examples/generics_and_traits.velo -o /tmp/generics.wasm
./target/debug/velo run --allow-fs . --allow-fs /tmp --allow-env veloc/src/main.velo -- build --profile systems examples/systems_arena_and_crypto.velo -o /tmp/systems.wasm
wasmtime /tmp/generics.wasm
./target/debug/velo build --target native veloc/src/main.velo -o /tmp/veloc1
/tmp/veloc1 build veloc/src/main.velo -o /tmp/veloc2.wasm
wasmtime --dir=. --dir=/tmp /tmp/veloc2.wasm build veloc/src/main.velo -o /tmp/veloc3.wasm
cmp /tmp/veloc2.wasm /tmp/veloc3.wasm

# Generar binario nativo standalone e inspeccionar la LLVM IR
./target/debug/velo build --target native --emit-llvm examples/hello.velo -o hello_native
./hello_native
```

---

## 5. Interoperabilidad Nivel 1 y Nivel 2 C-ABI y WebAssembly (`VELO-SPEC-014`, `VELO-SPEC-019`)

```zsh
# 1. VELO llamando a C99 nativo (escalares Nivel 1 y `Decimal` + structs `#[repr(C)]` Nivel 2; requiere `--profile systems` y `effects [ffi.unsafe]`)
./target/debug/velo run --target native --profile systems \
  --link examples/interop/c_helper.c examples/interop/c_calls.velo
./target/debug/velo run --target native --profile systems \
  --link examples/interop/c_level2_helper.c examples/interop/c_level2_calls.velo

# 2. C99/C++/Rust llamando a una biblioteca VELO vía cabecera `.h` (`VeloDecimal` + `#[repr(C)]`) y objeto `.o`
./target/debug/velo build --target native --emit-c-header level2_exports.h \
  examples/interop/level2_exports.velo -o level2_exports.o

# 3. JavaScript/TypeScript y Navegador llamando a VELO vía bindings `.mjs` + `.d.ts` (decimales `BigInt` exactos + structs tipados)
./target/debug/velo build --emit-web-bindings ./web_out \
  examples/interop/level2_exports.velo -o ./web_out/level2_exports.wasm

# Demo interactiva HTML + WebAssembly
./target/debug/velo build examples/web/invoice.velo -o examples/web/invoice.wasm
python3 -m http.server 8080 --directory examples/web
# Abrir http://localhost:8080 (o abrir examples/web/index.html directamente)
```

---

## 6. Perfiles del lenguaje (`--profile`)

- `easy` *(por defecto)*: ergonomía general; prohíbe efectos de bajo nivel `hw.*` y `sys.unsafe` (`E0502`).
- `pro`: eleva automáticamente las advertencias de `Result` sin gestionar (`W0101`) a error (`--deny unused-result`).
- `systems`: habilita efectos de bajo nivel (`hw.mmio`, `sys.unsafe`) manteniendo todas las verificaciones de tipos, decimales y memoria.

---

## 7. Pruebas de Regresión y Benchmarks Reproducibles

```zsh
# Suite completa: compilador, runtime, ownership, efectos, módulos, colecciones, generics/traits, closures/slices, hashmap/std::text, concurrencia estructurada, interop Nivel 1/2 C/WASM, velo doc, enteros fijos/Bytes/SHA-256, Box/&mut [T]/HashSet, E/S OS/WASI y CSPRNG Default-Deny, VELO SYSTEMS (unsafe/punteros/Arena/zeroize/ct_*), mini-compilador self-hosting, poscuántico std::sha3 / ML-KEM-768 / ChaCha20-Poly1305 AEAD / sobres VPQ / firmas ML-DSA-65 e interop en vivo OpenSSL 3.6.2, velo lsp, velo test v2 (std::testing con shrinking y efectos mockeables), compilador self-hosting veloc Etapa 1–Etapa 3 con punto fijo (`veloc2.wasm == veloc3.wasm`), paridad y VPM (`AT-01..AT-41`)
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings

# Benchmarks reproducibles contra C, Rust, Bun, Python y Node.js
python3 benchmarks/run_benchmarks.py
```
