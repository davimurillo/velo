# Guía de Inicio Rápido — VELO v0.1

## 1. Requisitos del entorno

- **Compilar el toolchain desde fuente:** Rust estable (`rustc` / `cargo`, fijado en `rust-toolchain.toml`).
- **Ejecución por defecto (sandbox WebAssembly/WASI):** `wasmtime`.
- **Compilación nativa opcional (`--target native`):** `clang` (LLVM) y `cargo build -p velo-rt-ffi`.

Verifique su entorno en cualquier momento con:

```zsh
cargo build --bin velo && cargo build -p velo-rt-ffi
./target/debug/velo doctor
```

---

## 2. Crear y ejecutar un proyecto VELO

```zsh
./target/debug/velo new mi_app
cd mi_app

# Verificar tipos, decimales, ownership CFG y efectos Default Deny
../target/debug/velo check

# Ejecutar en el sandbox WebAssembly/WASI (Default Deny)
../target/debug/velo run

# Ejecutar pruebas nativas (`fn test_*()`)
../target/debug/velo test

# Formatear código canónicamente (o validar en CI con `--check`)
../target/debug/velo fmt --check
```

---

## 3. Compilar a binario nativo con LLVM

```zsh
# Ejecutar en modo nativo (arm64 Mach-O en Apple Silicon)
./target/debug/velo run --target native examples/decimal_exact.velo

# Generar binario nativo standalone e inspeccionar la LLVM IR
./target/debug/velo build --target native --emit-llvm examples/hello.velo -o hello_native
./hello_native
```

---

## 4. Perfiles del lenguaje (`--profile`)

- `easy` *(por defecto)*: ergonomía general; prohíbe `hw.*` y `sys.unsafe`.
- `pro`: activa automáticamente `--deny unused-result` (`W0101` se eleva a error).
- `systems`: habilita efectos de bajo nivel (`hw.mmio`, `sys.unsafe`) manteniendo todas las verificaciones de memoria, tipos y decimales.

---

## 5. Pruebas de regresión y benchmarks

```zsh
# Suite completa del compilador, runtime, memoria, efectos, paridad WASM/LLVM y toolchain
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings

# Benchmarks reproducibles contra C, Rust, Bun, Python y Node.js
python3 benchmarks/run_benchmarks.py
```
