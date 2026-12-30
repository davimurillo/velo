# VELO-SPEC-030: `velo test` v2 — Property-Based Testing (`std::testing`) y Capacidades de Efectos Deterministas/Mockeables

- **ID:** `VELO-SPEC-030`
- **Versión:** `0.6.0`
- **Estado:** `VERIFIED`
- **Dependencias:** `VELO-SPEC-006`, `VELO-SPEC-007`, `VELO-SPEC-008`, `VELO-SPEC-012`, `VELO-SPEC-016`, `VELO-SPEC-020`, `VELO-SPEC-022`

## 1. Propósito

Evolucionar el sistema de pruebas nativo de VELO (`velo test`) con dos pilares de ingeniería determinista y verificable:

1. **Biblioteca estándar `std::testing` (100% VELO puro)** para **Property-Based Testing** con generador determinista **SplitMix64 (`Rng`)**, sesgo automático a valores frontera, **shrinking automático hacia el contraejemplo mínimo** para `Int64`, pares `(Int64, Int64)`, `Decimal` financiero exacto (sin `Float64`) y `Bytes`, además de helpers de formateo y reporte con semilla reproducible.
2. **Capacidades de efectos deterministas y mockeables en `velo test`** con paridad bit-a-bit entre los backends **WebAssembly/WASI (`wasm32-wasi`)** y **LLVM Nativo (`--target native`)**, manteniendo estrictamente la seguridad **Default Deny**:
   - Corrección y refuerzo de paridad Default-Deny en `velo test --target native` (el runner nativo ahora ejecuta cada `fn test_*()` dentro de `run_native_with_caps` con `__VELO_SANDBOX=1`).
   - Semilla maestra explícita y reproducible (`--seed <u64>`) + filtro de casos (`--filter <substr>`).
   - **Sistema de archivos mock efímero aislado por caso de prueba (`--mock-fs`, `--mock-fs-file <rel=content>`)**: cada `fn test_*()` recibe un directorio virtual limpio montado como `.` sin acceso a archivos del host ni contaminación entre pruebas, y se destruye automáticamente al concluir el caso.
   - **CSPRNG determinista mockeable exclusivo de pruebas (`--mock-random`)**: cuando se habilita explícitamente en `velo test`, `std::crypto::random_bytes(n)` utiliza un flujo **SplitMix64** idéntico en WASM y LLVM Nativo inicializado desde `--seed`, permitiendo pruebas reproducibles bit-a-bit de criptografía post-cuántica (`ML-KEM-768`, `ML-DSA-65`, `VPQ\x01`), nonces y protocolos sin leer entropía del host.
   - **Entorno sintético aislado (`--env KEY=VAL`, `--mock-all`)**: expone únicamente variables explícitamente declaradas (y `VELO_TEST_SEED=<seed>` cuando aplica), sin filtrar jamás variables del host.

## 2. Contrato de la Biblioteca Estándar `std::testing`

Módulo registrado en `standard_library/core/testing.velo` (`import std::testing`).

### 2.1 PRNG Determinista (`Rng` — SplitMix64)
- `pub struct Rng { pub state: UInt64 }`
- `Rng::new(seed: UInt64) -> Rng`
- `next_u64(&mut self) -> UInt64`: paso SplitMix64 exacto:
  - `state = state.wrapping_add(0x9e3779b97f4a7c15u64)`
  - `z = (state ^ (state >> 30)).wrapping_mul(0xbf58476d1ce4e5b9u64)`
  - `z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111ebu64)`
  - `return z ^ (z >> 31)`
- `next_bool(&mut self) -> Bool`
- `next_i64_range(&mut self, min: Int64, max: Int64) -> Int64`: muestreo sin sesgo modular (*rejection sampling* en aritmética `UInt64`, seguro incluso en todo el rango `[Int64::MIN, Int64::MAX]`).
- `next_decimal(&mut self, min_units: Int64, max_units: Int64, scale: Int64) -> Decimal`: construye valores exactos `Decimal::from_i64(units).div_exact(10^scale)` (`scale` acotado a `0..=18`, cero `Float64`).
- `next_bytes(&mut self, min_len: Int64, max_len: Int64) -> Bytes`
- `next_ascii_string(&mut self, min_len: Int64, max_len: Int64) -> String`: ASCII imprimible (`0x21..=0x7E`) validado con `String::from_utf8`.
- `fork(&mut self) -> Rng`: deriva un sub-generador determinista independiente.

### 2.2 Configuración y Reportes de Propiedades (Puros — Cero Efectos)
- `pub struct PropConfig { pub seed: UInt64, pub cases: Int64, pub max_shrinks: Int64 }`
  - `PropConfig::new(seed: UInt64, cases: Int64) -> PropConfig` (`max_shrinks = 256`)
  - `PropConfig::with_shrinks(seed: UInt64, cases: Int64, max_shrinks: Int64) -> PropConfig`
- `pub struct Int64PropReport` (`passed`, `cases_run`, `seed`, `initial_counterexample`, `minimal_counterexample`, `shrink_steps`)
- `pub struct Int64PairPropReport` (`passed`, `cases_run`, `seed`, `initial_a`, `initial_b`, `minimal_a`, `minimal_b`, `shrink_steps`)
- `pub struct DecimalPropReport` (`passed`, `cases_run`, `seed`, `scale`, `initial_units`, `minimal_units`, `initial_counterexample`, `minimal_counterexample`, `shrink_steps`)
- `pub struct BytesPropReport` (`passed`, `cases_run`, `seed`, `initial_len`, `minimal_counterexample`, `shrink_steps`)

### 2.3 Motores de Verificación y Shrinking Automático (100% Puros)
- `check_i64(cfg: PropConfig, min: Int64, max: Int64, prop: fn(Int64) -> Bool) -> Int64PropReport`:
  - Explora primero valores frontera dentro de `[min, max]` (`0`, `min`, `max`, `1`, `-1`) antes de continuar con `Rng`.
  - Ante cualquier contraejemplo `failing`, ejecuta shrinking hacia `target = clamp(0, min, max)`:
    1. Prueba `target` directo.
    2. Búsqueda binaria determinista entre límite aprobatorio `pass` y límite fallido `fail` (`O(log2 |fail - target|)`).
    3. Refinamiento local para propiedades periódicas/no monótonas probando desplazamientos cercanos a `target` y mitades sucesivas.
- `check_i64_pair(cfg: PropConfig, min_a: Int64, max_a: Int64, min_b: Int64, max_b: Int64, prop: fn(Int64, Int64) -> Bool) -> Int64PairPropReport`:
  - Encoge `a` fijando `b`, luego `b` fijando `a`, y repite una pasada adicional si alguno disminuyó.
- `check_decimal(cfg: PropConfig, min_units: Int64, max_units: Int64, scale: Int64, prop: fn(Decimal) -> Bool) -> DecimalPropReport`:
  - Genera y encoge en unidades enteras exactas (`Int64`), convirtiendo exactamente mediante `div_exact(10^scale)` sin jamás pasar por `Float64`.
- `check_bytes(cfg: PropConfig, min_len: Int64, max_len: Int64, prop: fn(Bytes) -> Bool) -> BytesPropReport`:
  - Fase 1 (longitud): prueba vacío (`min_len`), mitades izquierda/derecha y eliminación por elemento (*delta debugging*).
  - Fase 2 (contenido): para cada byte restante, prueba `0x00u8` y búsqueda binaria descendente hacia `0x00u8`.

### 2.4 Formateo y Helpers de Integración con `velo test`
- Puros: `format_u64`, `format_i64`, `format_scaled_i64`, `format_i64_failure`, `format_i64_pair_failure`, `format_decimal_failure`, `format_bytes_failure`.
- Con efectos declarados:
  - `test_seed(fallback: UInt64) -> UInt64 effects [env.read]`: lee `VELO_TEST_SEED` vía `std::env::var` (parseando `UInt64` decimal exacto); si está ausente o denegada, devuelve `fallback`.
  - `assert_i64_prop(name: String, r: &Int64PropReport) -> Unit effects [io.stderr]`: si `!r.passed`, emite el reporte completo con semilla y contraejemplo mínimo a `stderr` y falla con `assert(false)`.
  - Equivalentes `assert_i64_pair_prop`, `assert_decimal_prop`, `assert_bytes_prop`.

## 3. Contrato del Runner `velo test` v2 y Capacidades Mockeables

### 3.1 Opciones CLI de `velo test`
- `--seed <u64>`: fija la semilla maestra determinista. Cuando no se especifica, `velo test` elige una semilla imprimible (`u64`) y la reporta en salida estándar; ante cualquier fallo imprime `reproduce with: velo test --seed <SEED>`.
- `--filter <substr>`: ejecuta únicamente las funciones `fn test_*()` cuyo nombre contenga `<substr>`.
- `--mock-fs`: habilita un directorio temporal efímero nuevo y vacío para cada `fn test_*()` (montado como `.` en WASI y como `current_dir` + `__VELO_ALLOW_FS` en Nativo), eliminado automáticamente tras cada caso.
- `--mock-fs-file <rel=content>` (repetible; implica `--mock-fs`): precarga un archivo de fixture relativo dentro del sandbox efímero de cada prueba. Rechaza rutas absolutas, `..` o vacías con código de salida `2`.
- `--mock-random`: habilita `std::crypto::random_bytes(n)` con flujo determinista SplitMix64 inicializado con `--seed` (`__VELO_ALLOW_RANDOM=1` + `__VELO_MOCK_RANDOM_SEED=<seed>`).
- `--mock-all`: equivale a habilitar `--mock-fs`, `--mock-random` y exponer `VELO_TEST_SEED=<seed>` (entorno sintético puro sin variables del host).
- Compatibilidad completa con `--allow-fs <dir>`, `--allow-env[=<KEY>]`, `--env <KEY=VAL>`, `--allow-random`, `-- <args...>`, `--target <wasm32-wasi|native>`, `--profile <easy|pro|systems>`.

### 3.2 Garantías de Seguridad (Default Deny)
1. **Sin banderas de capacidad**, `velo test` deniega FS, ENV y CSPRNG en **ambos** backends (`wasm32-wasi` y `native`), devolviendo `Err(PermissionDenied = 14)`.
2. **`--mock-random` NO existe en `velo run`** y `RunCapabilities` continúa bloqueando cualquier clave con prefijo `__VELO_*` provista por `--env` o `--allow-env`, evitando que código en producción degrade jamás el CSPRNG real del sistema operativo/WASI.
3. **`--mock-fs`** nunca monta rutas del host; cualquier intento de escape (`../`, `/etc/hosts`) falla con `Err(PermissionDenied = 14)` tanto en WASI como en LLVM Nativo.
4. **Cero cambios incompatibles de ABI:** se mantiene `VELO_ABI_V0_4` (`0x00000400`) y cero importaciones WASI adicionales para módulos que no usen `crypto.random`.

## 4. Criterios de Aceptación (`AT-34a..d`)

- `AT-34a`: Verificación pura de `std::testing` (`Rng`, `check_i64`, `check_i64_pair`, `check_decimal`, `check_bytes`) en **WASM y LLVM Nativo**: propiedades financieras exactas que pasan (100+ casos, cero `Float64`) y propiedades deliberadamente falsas que encogen exactamente hasta el contraejemplo mínimo (`x < 50` -> `50`, `x % 7 != 0` en `[1, 1000]` -> `7`, `Decimal < 1.25` -> `1.25`, `Bytes` sin `0xFF` -> `[0xFF]` de longitud 1).
- `AT-34b`: Reproducción exacta por semilla (`velo test --seed <N>` y `--filter`), lectura de `VELO_TEST_SEED` mediante `std::testing::test_seed`, reporte legible en `stderr` con contraejemplo mínimo y sugerencia `reproduce with: velo test --seed <N>`, y verificación de que `velo test --seed` no filtra variables del host (`HOME` inaccesible).
- `AT-34c`: Capacidades mockeables en `velo test` en **WASM y LLVM Nativo**:
  - Default-Deny sin banderas: `fs`, `env` y `random_bytes` devuelven `PermissionDenied (14)` en ambos backends (incluyendo `--target native`).
  - `--mock-fs` + `--mock-fs-file`: fixtures disponibles como rutas relativas, aislamiento total entre `test_a` y `test_b`, bloqueo de escapes (`../` y absolutos), y limpieza completa sin archivos residuales.
  - `--mock-random --seed <N>`: `std::crypto::random_bytes(32)` (y generación de claves `ML-KEM-768` / `std::testing::Rng::new(N)`) produce exactamente los mismos bytes bit-a-bit entre WASM y LLVM Nativo, y cambia al variar `--seed`.
- `AT-34d`: Ejecución del ejemplo completo `examples/property_testing_financial.velo` en WASM y LLVM Nativo, verificación de `velo --help` listando las nuevas opciones de `velo test` v2, completado de `std::testing` en `velo lsp`, y documentación bilingüe (`EN` + `ES`).
