# Benchmarks Reproducibles de VELO `v0.8.0-dev` (rama `feature/VELO-08`; base `v0.7.0`)

*Idioma: [English](./RESULTS.md) | Español*

Todos los resultados siguientes son reproducibles directamente desde este repositorio mediante:

```bash
cargo build --release --bin velo
cargo build --release -p velo-rt-ffi
python3 benchmarks/run_benchmarks.py
```

- **Host:** `arm64 / macOS` (Apple Silicon), `wasmtime 52.0.1`.
- **Metodología:** 1 ejecución de calentamiento + **11** ejecuciones cronometradas de extremo a extremo por fila (mínimo, mediana y máximo en milisegundos; `v0.7.0` usaba 5). Las filas de cada tabla se ejecutan **intercaladas por rondas**, así la carga de fondo del equipo afecta por igual a todas las implementaciones. Cada fila verifica su salida exacta esperada antes de cronometrarse. Las filas de pocos milisegundos están dominadas por el arranque del proceso (~3 ms en un binario nativo mínimo) y tienen máximos ruidosos: la mediana es la cifra de referencia.
- **Línea base de arranque Wasmtime:** `5.35 ms` de mediana (`wasmtime run hello.wasm`).
- **Nota sobre decimales exactos:** Toda operación financiera de VELO usa aritmética `Decimal` nativa de 128 bits base 10 (`38` dígitos significativos, cero `Float64`, `RoundingMode::HALF_EVEN` / `HALF_UP`). Las referencias de C y Rust usan **escala fija manual** (`__int128`/`i128` con la escala conocida en compilación), que no comprueba desbordamientos de escala ni alinea escalas dinámicamente.
- **Nota sobre Blood y Rattle:** `benchmarks/run_benchmarks.py` incluye implementaciones de referencia con autodetección para [**Blood**](https://github.com/anomalyco/blood) y [**Rattle**](https://github.com/anthropics/rattle). En este equipo no están instalados y **no se fabrican métricas sintéticas** (`N/A`).

### Qué cambió desde `v0.7.0` (`VELO-SPEC-039`)

- **Motor `Decimal` nativo en línea:** el backend LLVM emite caminos rápidos en línea para `+`, `-`, `*`, comparaciones y `div_round` (operandos que caben en 64 bits) y **versiones especializadas por escala** cuando el compilador infiere la escala de cada operando (en `div_round` con escala objetivo constante, el desplazamiento es constante y LLVM convierte la división entre constante en multiplicaciones); cualquier otro caso llama al motor exacto de siempre, por lo que los resultados no cambian. Benchmark 2 (nativo) pasa de `8.34 ms` a `3.14 ms` (C `3.92 ms`, Rust `3.50 ms`); Benchmark 3 de `6.50 ms` a `3.30 ms`; Benchmark 2b (5M operaciones) de `187 ms` y Benchmark 3b (2M cuotas) de `62.8 ms` (ambos medidos con el compilador `v0.7.0` en este equipo) a `7.80 ms` y `7.69 ms` (C `3.73`/`8.80 ms`, Rust `6.62`/`10.61 ms`). **En las filas de 50k/20k operaciones domina el arranque del proceso** (~3 ms); la comparación fiable con C y Rust son los Benchmarks 2b/3b.
- **Binarios nativos `~47x` más pequeños y arranque al nivel de C:** el enlazado usa `-dead_strip` (macOS) / `--gc-sections` (Linux) y el runtime nativo ya no arrastra la maquinaria de pánico/*backtrace* de la biblioteca estándar de Rust (salida por `write(2)` directo, `panic = "abort"`, sin índices con pánico en el motor `Decimal` y, en macOS, divisiones de 128 bits de libSystem): `1,569,448 B` → `33,656 B` para el bucle entero; un `hello world` arranca en el mismo tiempo que su equivalente en C (antes `~0.25 ms` más).
- **`Decimal` desempaquetado con desoptimización:** las funciones con aritmética `Decimal` de escala inferida se compilan en dos copias. En la copia rápida esos valores son enteros `i128` en su escala fija, con una comprobación de rango por operación, y LLVM optimiza el bucle como aritmética entera. Si un valor se acerca al límite de 38 dígitos, la ejecución pasa a la copia genérica y repite la operación con el motor exacto, así que los resultados no cambian. Benchmark 2b: `15.06 ms` → `7.80 ms`.
- **Nuevas referencias C y Rust** en los Benchmarks 2 y 3, y **Benchmarks 2b/3b escalados** para que el arranque no oculte el coste por operación.
- **Referencia en C para la suite poscuántica (Benchmark 4):** OpenSSL produce el mismo checksum que VELO; VELO nativo `9.00 ms` frente a C/OpenSSL `5.42 ms`.
- **Coste de M35 (`VELO-SPEC-038`):** `veloc check` ahora también baja a IR y ejecuta el comprobador de ownership, por lo que el Benchmark 5b sube de `24.81 ms` a `56.29 ms`; el bootstrap nativo (Benchmark 6) sube de `360.17 ms` a `440.79 ms` por el comprobador y sus tablas laterales. Se reporta tal como se midió.
- **Historial:** de `v0.6` a `v0.7.0`, el Benchmark 2 nativo pasó de `22.72 ms` a `8.34 ms` y el Benchmark 3 de `14.90 ms` a `6.50 ms`; `veloc` creció de las Etapas 1–2 Parte 1 (`460,684 B`) al lenguaje completo (`1,030,502 B` en `v0.7.0`).

## Tamaños Binarios y Tiempos de Compilación

| Programa | Tamaño WASM | Compilación WASM | Tamaño Nativo LLVM | Compilación Nativo LLVM |
|---|---:|---:|---:|---:|
| `benchmarks/int_loop/bench.velo` | `10,616 B` | `700.88 ms` | `33,656 B` | `79.00 ms` |
| `benchmarks/decimal_ledger/bench.velo` | `10,646 B` | `15.13 ms` | `34,808 B` | `81.53 ms` |
| `benchmarks/decimal_rounding/bench.velo` | `10,657 B` | `10.19 ms` | `35,024 B` | `79.50 ms` |
| `benchmarks/pqc_suite/bench.velo` | `162,097 B` | `42.44 ms` | `537,224 B` | `444.44 ms` |
| `veloc/src/main.velo` (`veloc` completo, 17 módulos) | `1,144,677 B` | `338.9 ms` | `1,284,992 B` | `3713.9 ms` |

## Benchmark 1 — Bucle Entero `Int64` (20,000,000 iteraciones, esperado: `33648008`)

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo al más rápido |
|---|---:|---:|---:|---:|
| Rust (`rustc -O`) | 80.36 | 79.81 | 83.12 | 1.00x |
| **VELO v0.8.0-dev (LLVM Nativo `--target native`)** | **80.76** | 79.28 | 83.13 | 1.00x |
| C (`Apple clang -O3`) | 81.30 | 79.76 | 84.09 | 1.01x |
| **VELO v0.8.0-dev (WASM/WASI + Wasmtime)** | **101.66** | 99.87 | 102.89 | 1.27x |
| Bun 1.4.4 (JSC JIT) | 674.94 | 655.37 | 682.55 | 8.40x |
| Python 3.12 (CPython) | 1593.79 | 1586.84 | 1613.19 | 19.83x |
| Node.js v24 (V8 JIT) | 2927.37 | 2920.50 | 2949.29 | 36.43x |
| Blood ([`anomalyco/blood`](https://github.com/anomalyco/blood), `benchmarks/int_loop/bench.blood`) | N/A | N/A | N/A | *No instalado en este equipo (soporta macOS arm64 mediante instalación opcional)* |
| Rattle ([`anthropics/rattle`](https://github.com/anthropics/rattle), `benchmarks/int_loop/bench.rt`) | N/A | N/A | N/A | *Incompatible con macOS `arm64` (exige Linux `x86-64` con AVX2)* |

## Benchmark 2 — Contabilidad Decimal Financiera Exacta (50,000 tx, esperado: `14755605.0000`)

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo al más rápido |
|---|---:|---:|---:|---:|
| **VELO v0.8.0-dev (LLVM Nativo `--target native`)** | **3.14** | 2.58 | 4.32 | 1.00x |
| Rust (`rustc -O`, `i128` escala fija manual) | 3.50 | 3.07 | 3.95 | 1.11x |
| C (`-O3`, `__int128` escala fija manual) | 3.92 | 3.66 | 4.85 | 1.25x |
| **VELO v0.8.0-dev (WASM/WASI, Decimal nativo 128b)** | **8.02** | 7.79 | 9.31 | 2.55x |
| Bun 1.4.4 (BigInt escala fija manual) | 11.37 | 10.61 | 12.41 | 3.62x |
| Python 3.12 (decimal.Decimal C libmpdec) | 29.21 | 27.68 | 29.92 | 9.31x |
| Node.js v24 (BigInt escala fija manual) | 119.21 | 87.01 | 125.54 | 37.97x |
| Blood ([`anomalyco/blood`](https://github.com/anomalyco/blood), `i128` escala fija manual `bench.blood`) | N/A | N/A | N/A | *No instalado en host; sin literales `Decimal` base-10 nativos* |
| Rattle ([`anthropics/rattle`](https://github.com/anthropics/rattle), `i128` escala fija manual `bench.rt`) | N/A | N/A | N/A | *Requiere Linux `x86-64` AVX2; decimales en `AnTT mathlib`, sin literales financieros nativos* |

## Benchmark 2b — Contabilidad Decimal Escalada (5,000,000 tx)

Mismo programa con `n = 5,000,000`. Con la escala fija conocida en compilación, `clang -O3` reduce el bucle de C casi por completo (su tiempo es prácticamente el arranque del proceso); VELO conserva escala dinámica y exactitud verificada en cada operación.

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo al más rápido |
|---|---:|---:|---:|---:|
| C (`-O3`, `__int128` escala fija manual) | 3.73 | 3.47 | 4.85 | 1.00x |
| Rust (`rustc -O`, `i128` escala fija manual) | 6.62 | 6.08 | 8.19 | 1.78x |
| **VELO v0.8.0-dev (LLVM Nativo `--target native`)** | **7.80** | 7.28 | 41.78 | 2.09x |
| **VELO v0.8.0-dev (WASM/WASI + Wasmtime)** | **197.85** | 191.82 | 202.66 | 53.05x |

## Benchmark 3 — División Exacta `/ 3` con Redondeo Bancario `HALF_EVEN` (20,000 cuotas, esperado: `4733100.00`)

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo al más rápido |
|---|---:|---:|---:|---:|
| **VELO v0.8.0-dev (LLVM Nativo `--target native`)** | **3.30** | 2.74 | 4.18 | 1.00x |
| Rust (`rustc -O`, `i128` HALF_EVEN manual) | 3.64 | 3.20 | 4.15 | 1.11x |
| C (`-O3`, `__int128` HALF_EVEN manual) | 3.98 | 3.78 | 4.82 | 1.21x |
| **VELO v0.8.0-dev (WASM/WASI, div_round HALF_EVEN)** | **6.89** | 6.21 | 7.55 | 2.09x |
| Bun 1.4.4 (BigInt HALF_EVEN manual) | 10.45 | 9.91 | 11.09 | 3.17x |
| Python 3.12 (decimal.Decimal ROUND_HALF_EVEN) | 28.79 | 26.81 | 29.70 | 8.74x |
| Node.js v24 (BigInt HALF_EVEN manual) | 91.78 | 87.38 | 95.07 | 27.85x |
| Blood / Rattle (solo primitivas tipo C/Rust) | N/A | N/A | N/A | *Sin motor decimal financiero `RoundingMode::HALF_EVEN` nativo en el lenguaje* |

## Benchmark 3b — Redondeo `HALF_EVEN` Escalado (2,000,000 cuotas)

`div_round` tiene camino rápido en línea (división de 64/128 bits en registros y los 6 modos de redondeo); los casos fuera de rango siguen en el motor exacto.

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo al más rápido |
|---|---:|---:|---:|---:|
| **VELO v0.8.0-dev (LLVM Nativo `--target native`)** | **7.69** | 7.23 | 9.75 | 1.00x |
| C (`-O3`, `__int128` HALF_EVEN manual) | 8.80 | 8.38 | 26.33 | 1.14x |
| Rust (`rustc -O`, `i128` HALF_EVEN manual) | 10.61 | 10.30 | 11.82 | 1.38x |
| **VELO v0.8.0-dev (WASM/WASI + Wasmtime)** | **82.06** | 80.76 | 85.59 | 10.67x |

## Benchmark 4 — Suite Poscuántica en VELO Puro (`ML-KEM-768 + AEAD 1KB + ML-DSA-65`)

Checksum SHA3-256 determinista esperado: `09294e7988c783a4b429867b7a1e47312b4167da8f7b452b2fc0acde465ba485`. La versión VELO es 100% VELO puro, sin dependencias FFI en C. La referencia en C (`benchmarks/pqc_suite/bench_openssl.c`) ejecuta la misma suite determinista con OpenSSL (implementación de producción con rutinas optimizadas en ensamblador) y produce **el mismo checksum**, lo que valida de forma cruzada el `VPQ\x01`, el texto cifrado ML-KEM-768 y la firma ML-DSA-65 de VELO contra OpenSSL. Ambos tiempos incluyen el arranque del proceso (~2.3–2.5 ms) y el de OpenSSL incluye además la carga de sus *providers*.

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo al más rápido |
|---|---:|---:|---:|---:|
| C (`-O3`, OpenSSL 3.6.2 libcrypto estática) | 5.42 | 5.11 | 10.55 | 1.00x |
| **VELO v0.8.0-dev Puro (LLVM Nativo `--target native`)** | **9.00** | 8.84 | 26.93 | 1.66x |
| **VELO v0.8.0-dev Puro (WASM/WASI + Wasmtime)** | **27.08** | 26.51 | 48.33 | 4.99x |

## Benchmark 5 — Verificador del Compilador Self-Hosting `veloc`

### 5a — `veloc check benchmarks/veloc_self_parse/bench_sample.velo`

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo al más rápido |
|---|---:|---:|---:|---:|
| **veloc v0.8.0-dev (LLVM Nativo `--target native`) check sample** | **4.37** | 4.05 | 9.42 | 1.00x |
| **veloc v0.8.0-dev (WASM/WASI + Wasmtime) check sample** | **14.03** | 13.42 | 22.69 | 3.21x |

### 5b — Auto-verificación sobre sí mismo (`veloc check veloc/src/checker.velo` — 0 errores, incluye ownership)

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo al más rápido |
|---|---:|---:|---:|---:|
| **veloc v0.8.0-dev (LLVM Nativo `--target native`) check checker.velo** | **56.29** | 54.92 | 58.01 | 1.00x |
| **veloc v0.8.0-dev (WASM/WASI + Wasmtime) check checker.velo** | **162.47** | 161.45 | 164.68 | 2.89x |

## Benchmark 6 — Bootstrap *Self-Hosting*: Compilar `veloc/src/main.velo` a `.wasm`

Antes de cronometrar, el runner construye la cadena `Stage 0 → veloc1.wasm → veloc2.wasm → veloc3.wasm` y un `veloc` LLVM Nativo, y **aborta si no se cumple `veloc2.wasm == veloc3.wasm == salida de veloc LLVM Nativo`** (`1,073,922 B`, bit a bit). El `veloc1.wasm` de Stage 0 pesa `1,144,677 B`.

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo al más rápido |
|---|---:|---:|---:|---:|
| Stage 0 (Rust `velo build`) -> veloc1.wasm | 344.97 | 329.91 | 389.46 | 1.00x |
| **veloc v0.8.0-dev (LLVM Nativo `--target native`) -> .wasm** | **440.79** | 428.49 | 509.53 | 1.28x |
| **veloc v0.8.0-dev (WASM/WASI + Wasmtime) -> veloc3.wasm** | **1065.53** | 1049.64 | 1135.03 | 3.09x |

---

## Matriz Comparativa y Disponibilidad en Host: VELO vs Blood (`anomalyco/blood`) vs Rattle (`anthropics/rattle`)

Por qué Blood y Rattle figuran como `N/A` en esta estación `arm64 / macOS` y cómo se comparan de forma verificable sus arquitecturas:

| Criterio | **VELO** (`v0.7.0` + `veloc` completo) | **Blood** ([`anomalyco/blood`](https://github.com/anomalyco/blood)) | **Rattle** ([`anthropics/rattle`](https://github.com/anthropics/rattle)) |
|---|---|---|---|
| **Madurez y Estabilidad** | ABI versionada (`VELO_ABI_V0_4`), cero crates Rust externos, `182` pruebas en el workspace (`AT-01..AT-41`) | Pre-alfa temprana (`v0.0.x`), sin compatibilidad garantizada antes de `1.0` | Vista previa experimental de investigación (Anthropic) |
| **Soporte Apple Silicon (`macOS arm64`)** | **Verificado nativamente** (LLVM Nativo + Wasmtime) | Soportado (macOS 15+ arm64 / Linux; no preinstalado aquí) | **No soportado** en repositorio oficial — exige **Linux x86-64 + AVX2**, 16–32 GiB RAM, ~10 GB disco, Bazelisk y bootstrap de ~4–6h |
| **`Decimal` Financiero Nativo (`0.1 + 0.2 == 0.3`)** | **Nativo en compilador/IR/runtime** (128 bits base-10, 6 modos de redondeo, `Money<C>`, cero `Float64`) | No (`i128`/`f64` estándar; escala fija manual con `i128` en `bench.blood`) | Sin literales monetarios nativos (enteros estilo Rust; propiedades matemáticas vía `AnTT mathlib`) |
| **Memoria y Seguridad** | Ownership + borrowing CFG/NLL sin GC obligatorio; perfil explícito `VELO SYSTEMS` `unsafe` | Semántica de valor + ownership léxico sin anotaciones explícitas de lifetimes | Seguridad tipo Rust + pruebas formales dependientes (`requires`/`ensures`/`#[total]`) vía `AnTT` |
| **Efectos y Permisos** | Efectos estáticos *Default Deny* (`E0501`) + permisos en ejecución (`--allow-fs`, `--allow-env`, `--allow-random`) | Efectos tipados (`needs {}` / `fails {}`) verificados en compilación | Diseño abierto en documentación para syscalls/hilos; foco en pruebas formales de código máquina |
| **Criptografía Poscuántica Integrada** | **Sí** (`ML-KEM-768`, `ML-DSA-65`, `ChaCha20-Poly1305`, `SHA-3`, verificada con OpenSSL 3.6.2) | Documentación advierte explícitamente no usar TLS/cripto pre-alfa en producción | Investigación en verificación formal; no enfocado en criptografía poscuántica |
| **Cómo medir en tu equipo** | Incluido en este repositorio | Instalar desde `anomalyco/blood` (`~/.blood/bin/blood`) y volver a ejecutar `python3 benchmarks/run_benchmarks.py` | Ejecutar en un equipo Linux x86-64 AVX2 con `rattle` instalado y lanzar `python3 benchmarks/run_benchmarks.py` |
