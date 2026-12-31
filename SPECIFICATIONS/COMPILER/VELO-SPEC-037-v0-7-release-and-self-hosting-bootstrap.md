# VELO-SPEC-037: Lanzamiento Oficial `VELO v0.7.0` — Compilador *Self-Hosting* `veloc` Completo y Benchmark de Bootstrap

- **ID:** `VELO-SPEC-037`
- **Versión:** `0.7.0`
- **Estado:** `VERIFIED`
- **Dependencias:** `VELO-ADR-008`, `VELO-SPEC-032`, `VELO-SPEC-033`, `VELO-SPEC-034`, `VELO-SPEC-035`, `VELO-SPEC-036`

## 1. Propósito

Cerrar el ciclo `v0.7.0-dev` (Hitos M30–M33) y publicar oficialmente **`VELO v0.7.0`** (Hito M34), cuyo eje es el compilador *self-hosting* **`veloc`** escrito en 100% VELO puro (`veloc/src/`, 16 módulos) con cobertura completa del lenguaje y punto fijo de autocompilación bit-a-bit:

1. **Metadatos de lanzamiento:** elevación de versión en `[workspace.package]` (`Cargo.toml`) y en el manifiesto VPM `veloc/velo.toml` a **`0.7.0`**; `velo --version`, `velo doctor`, `velo doc` y `velo lsp` (`serverInfo.version`) reportan `0.7.0` vía `CARGO_PKG_VERSION`.
2. **Preservación aditiva de ABI:** sin cambios en `VELO_ABI_V0_4` (`0x0000_0400`); `v0.7.0` no introduce primitivas C-ABI nuevas.
3. **Benchmark 6 — Bootstrap *Self-Hosting*:** medición reproducible del costo de compilar `veloc/src/main.velo` a `.wasm` con tres compiladores distintos, verificando el punto fijo antes de medir.
4. **Documentación bilingüe sincronizada** (`README`, `CHANGELOG`, `GETTING_STARTED`, `LANGUAGE_TOUR`, `SECURITY`, `benchmarks/RESULTS`, `REGISTRY`) con `v0.7.0` como versión publicada.

## 2. Cadena de Bootstrap Verificada

```text
Stage 0 (Rust `velo build`)      veloc/src/main.velo ──► veloc1.wasm
veloc1.wasm (Wasmtime)           veloc/src/main.velo ──► veloc2.wasm
veloc2.wasm (Wasmtime)           veloc/src/main.velo ──► veloc3.wasm
veloc_native (LLVM `--target native` de veloc)   main.velo ──► veloc_n.wasm

Invariante de punto fijo:  veloc2.wasm == veloc3.wasm == veloc_n.wasm   (bit-a-bit)
```

La igualdad con `veloc_n.wasm` demuestra además que el backend WASM y el backend LLVM Nativo ejecutan `veloc` de forma determinista e idéntica.

## 3. Benchmark 6 (`benchmarks/run_benchmarks.py`)

- Compila `veloc1.wasm` (Stage 0) y `veloc_native`, genera `veloc2.wasm`/`veloc3.wasm` y **aborta si el punto fijo no se cumple**.
- Mide (1 calentamiento + 5 ejecuciones, mediana/mín/máx) la compilación de `veloc/src/main.velo` con: Stage 0 Rust, `veloc` WASM/WASI + Wasmtime y `veloc` LLVM Nativo.
- Resultados en `benchmarks/RESULTS.{md,es.md}` junto a los Benchmarks 1–5 re-medidos con `velo 0.7.0`.

## 4. Criterios de Aceptación (`AT-41a..d`)

- `AT-41a` (**Metadatos `v0.7.0` y ABI**): `velo --version` y `velo doctor` reportan `velo 0.7.0` con `ABI v0.4.0` (`0x00000400`); `veloc/velo.toml` declara `version = "0.7.0"`.
- `AT-41b` (**Punto Fijo de Tres Vías**): `veloc1 → veloc2 → veloc3` bajo Wasmtime y `veloc_native → veloc_n.wasm` producen `veloc2.wasm == veloc3.wasm == veloc_n.wasm`, y `veloc2.wasm` reporta `"ok":true` e `"ir_verified":true`.
- `AT-41c` (**Higiene de Fuentes `veloc`**): `velo fmt --check veloc/src` y `veloc check` multi-archivo sobre los 16 módulos `veloc/src/*.velo` con 0 errores.
- `AT-41d` (**Documentación, Benchmarks y Registro**): `VELO-SPEC-037` `VERIFIED`, `benchmarks/RESULTS.{md,es.md}` con `v0.7.0` y `Benchmark 6`, `CHANGELOG.{md,es.md}` con la sección `v0.7.0` publicada (sin `v0.7.0-dev` en progreso), `README.{md,es.md}`, `docs/*` y `SECURITY.{md,es.md}` en `0.7.0`, `SPECIFICATIONS/REGISTRY.md` con `VELO-SPEC-037`, y cero referencias personales.
