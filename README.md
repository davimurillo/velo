# VELO — Universal Programming Language (`v0.1.0`)

VELO es un lenguaje de programación independiente, multipropósito, seguro en memoria, determinista y con precisión decimal financiera nativa desde el compilador, la IR y el runtime.

## Capacidades Verificadas en `v0.1.0`

- **Motor Decimal Financiero Nativo (`#![no_std]`, cero `Float64`):** `0.1 + 0.2 == 0.3` exacto en compilación y ejecución, `Decimal` (38 dígitos base-10), `Decimal<P, S>`, los 6 modos de redondeo (`HALF_UP`, `HALF_EVEN`, `DOWN`, `UP`, `FLOOR`, `CEILING`), división explícita (`div_exact`, `div_round`), detección estricta de overflow y tipos financieros (`Money<C>`, `DynamicMoney`, `Rate<From, To>`).
- **Seguridad Semántica y de Memoria:** Inmutabilidad por defecto (`let` vs `let mut`), cero conversiones numéricas implícitas, orden determinista izquierda-a-derecha, `Result<T, E>` con advertencia obligatoria `W0101` + propagación `?` + descarte explícito `discard(...)`, verificador de **Ownership & Borrowing sobre CFG (NLL)** (`E0402–E0404`), y análisis transitivo de **Efectos *Default Deny*** (`E0501`) con perfiles (`easy`, `pro`, `systems`).
- **Doble Backend Oficial con Paridad Bit-a-Bit:**
  - `wasm32-wasi` *(por defecto)*: binarios `.wasm` standalone de ~5 KB ejecutados en el sandbox *Default Deny* de Wasmtime.
  - `native` (`--target native`): emisión de LLVM IR enlazada estáticamente con `velo-rt-ffi` (`VELO_ABI_V0_1` sobre `velo-rt-decimal`).
- **Toolchain `velo` y base VPM:** `velo new`, `velo init`, `velo check`, `velo build`, `velo run`, `velo test`, `velo fmt`, `velo doctor` y manifiesto `velo.toml` con validación SemVer y hashing SHA-256 (FIPS 180-4).
- **Cero dependencias externas de terceros** en todo el workspace Rust.

## Inicio Rápido

Consulte [`docs/GETTING_STARTED.md`](docs/GETTING_STARTED.md), el registro auditado [`SPECIFICATIONS/REGISTRY.md`](SPECIFICATIONS/REGISTRY.md) y los benchmarks reproducibles en [`benchmarks/RESULTS.md`](benchmarks/RESULTS.md).

```zsh
cargo build --bin velo && cargo build -p velo-rt-ffi
./target/debug/velo doctor
./target/debug/velo run examples/hello.velo
./target/debug/velo run examples/decimal_exact.velo
./target/debug/velo run --target native examples/ownership_and_try.velo
```
