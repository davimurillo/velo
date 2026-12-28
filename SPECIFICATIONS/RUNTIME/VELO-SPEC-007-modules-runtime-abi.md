# VELO-SPEC-007: Modelo de Módulos, Runtime Modular y ABI v0.1

- **ID:** `VELO-SPEC-007`
- **Versión:** `0.1.0`
- **Estado:** `SPECIFIED`
- **Dependencias:** `VELO-ADR-002`, `VELO-ADR-005`

## 1. Modelo de Módulos v0.1

- Cada archivo `.velo` define un módulo con su propio espacio de nombres léxico y una lista de ítems (`fn`, `struct`, `enum`, `const`, `type`).
- El punto de entrada de un programa ejecutable es `fn main() -> Result<Unit, Error> [effects [...]]` (o `fn main() -> Unit` en programas simples sin retorno de error).
- Los elementos del *prelude* (`Decimal`, `Money`, `Result`, `Ok`, `Err`, `RoundingMode`, `print`, etc.) están disponibles en el ámbito raíz estándar sin ocultar definiciones locales válidas.

## 2. Runtime Modular

El runtime se compone de módulos independientes que solo se incorporan cuando la aplicación los requiere:
- `velo-rt-abi`: definiciones de versión y códigos `AbiStatus` (`#![no_std]`).
- `velo-rt-core`: arranque, metadatos de versión ABI y terminación controlada (`#![no_std]`).
- `velo-rt-decimal`: motor decimal financiero exacto base-10 (`#![no_std]`, cero `f32`/`f64`).
- `velo-rt-memory`: contratos de dominios de memoria y allocators (`#![no_std]`).
- `velo-rt-io`: interfaz de E/S bajo capacidades (`Stdout`, `Stderr`, `Stdin`).

## 3. Contrato de ABI Versionada (`VELO_ABI_V0_1`)

- Versión empaquetada: `0x0000_0100` (`major=0, minor=1, patch=0`).
- Códigos de estado estables (`AbiStatus`):
  - `0`: `Ok`
  - `1`: `Overflow`
  - `2`: `DivisionByZero`
  - `3`: `NonTerminatingDivision`
  - `4`: `InvalidScale`
  - `5`: `InvalidFormat`
  - `6`: `CurrencyMismatch`
  - `7`: `AssertionFailed`
  - `8`: `IoError`

## 4. Contrato del Backend WebAssembly + WASI Preview 1 (Hito 3)

- **Imports WASI mínimos (Default Deny):** únicamente `wasi_snapshot_preview1::fd_write` (para `io.stdout`/`io.stderr`) y `wasi_snapshot_preview1::proc_exit` (para códigos de salida deterministas). Nunca importa acceso al sistema de archivos, red ni entorno del host.
- **Exportación estándar:** `_start () -> ()` conforme a WASI Preview 1 + `memory` exportada.
- **Representación en memoria lineal de `Decimal`:** 20 bytes alineados a 4 bytes: `(lo: u64, hi: u64, scale: u32)` con `mantissa = (hi << 64) | lo` en complemento a dos (`i128`) y `scale` en `0..=38`.
- **Seguridad del host:** Al ejecutarse bajo `wasmtime` sin flags `--dir` ni `--tcplisten`, el módulo compilado corre en un sandbox estricto sin acceso al disco ni a la red del sistema operativo.
