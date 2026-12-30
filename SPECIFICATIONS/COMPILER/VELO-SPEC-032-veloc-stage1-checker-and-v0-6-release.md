# VELO-SPEC-032: Compilador *Self-Hosting* `veloc` Etapa 1 (Parte 2: Verificador Semántico, de Tipos y Decimales Exactos en VELO Puro) y Lanzamiento `VELO v0.6.0`

- **ID:** `VELO-SPEC-032`
- **Versión:** `0.6.0`
- **Estado:** `VERIFIED`
- **Dependencias:** `VELO-SPEC-003`, `VELO-SPEC-004`, `VELO-SPEC-006`, `VELO-SPEC-008`, `VELO-SPEC-029`, `VELO-SPEC-030`, `VELO-SPEC-031`

## 1. Propósito

Completar la **Etapa 1 del compilador *self-hosted* `veloc`** escrito 100% en VELO puro incorporando análisis de nombres, verificación estática de tipos, reglas decimales financieras exactas, inmutabilidad por defecto y efectos *Default Deny* (`veloc/src/checker.velo` + subcomando `veloc check`), y cerrar el lanzamiento oficial **`VELO v0.6.0`** (*Versatile Engineering Language & Operations*) manteniendo compatibilidad binaria **`VELO_ABI_V0_4` (`0x00000400`)** y cero dependencias Rust externas.

## 2. Contrato de Arena Extendida de `veloc/src/ast.velo` y `veloc/src/parser.velo`

Para que `checker.velo` recorra cada nodo real del programa sin re-parsear texto:
- `Ast::block_stmts: Vec<Int64>`: secuencia contigua de IDs de sentencias por cada `STMT_BLOCK` (`stmt_lhs = start`, `stmt_rhs = count`, `stmt_extra = last_stmt`).
- `Ast::arg_exprs: Vec<Int64>`: secuencia contigua de argumentos/elementos por cada `EXPR_CALL`, `EXPR_METHOD`, `EXPR_ARRAY`, `EXPR_TUPLE`, `EXPR_STRUCT_LIT` y ramas `EXPR_MATCH` (`expr_extra = start`, `expr_rhs = count`; para `EXPR_IF`, `expr_lhs = cond`, `expr_rhs = then_blk`, `expr_extra = else_blk`; para `EXPR_CLOSURE`, `expr_ops = "block" | "expr"` + rango de parámetros en `closure_params`).
- `Ast::field_names` / `Ast::field_types` / `Ast::field_item_ids`: campos reales de `struct` y variantes de `enum`.
- `Ast::item_owner` / `Ast::method_of`: vinculación de métodos `impl Target` y `impl Trait for Target` al tipo dueño y `Self`.
- **Resolución de módulos locales en `veloc`:** cuando `veloc check` recibe un archivo de proyecto multi-archivo (por ejemplo `veloc/src/main.velo`), resuelve e indexa también sus módulos locales (`import diag { ... }`, etc.) junto con los módulos embebidos de `standard_library/core` (`std::*`).

## 3. Contrato del Verificador Semántico y Decimal (`veloc/src/checker.velo`)

### 3.1 Diagnósticos Estáticos Soportados
- **`E0201`** *(Identificador no declarado)*: variables, funciones, tipos o constantes fuera de alcance léxico (`if`/`while`/`for`/bloques/`fn`).
- **`E0301`** *(Incompatibilidad de tipos)*: anotaciones `let x: T = e`, asignaciones `x = e`, retornos `return e` frente a `-> R` (incluyendo `Ok(...)` / `Err(...)` sobre `Result<T, E>`), condiciones `if`/`while`/`assert` no booleanas, operadores binarios/unarios y acceso `?` fuera de `Result`.
- **`E0302`** *(Prohibición de conversiones implícitas)*: rechaza explícitamente asignaciones o mezcla de operandos entre `Int64`/`Int8..UInt64`, `Decimal` y `Float32`/`Float64` (`0.1f64`), exigiendo conversión explícita (`Decimal::from_i64`, `Int64::from_*`, `as`).
- **`E0303`** *(Aridad incorrecta)*: desacuerdo entre número de argumentos en llamadas a función o método y su firma declarada.
- **`E0304`** *(Uso indebido de `?`)*: operador `?` fuera de una función cuyo retorno sea `Result<T, E>`.
- **`E0305`** *(División `/` directa prohibida sobre `Decimal` y `Money`)*: exige `.div_exact(rhs)` o `.div_round(rhs, scale, RoundingMode::...)`.
- **`E0306`** *(Reglas de dominio financiero)*: incompatibilidad directa entre divisas diferentes (`Money<USD>` vs `Money<EUR>` sin conversión `Rate<USD, EUR>`).
- **`E0401`** *(Inmutabilidad por defecto)*: reasignación `x = val` o mutación de método mutante (`.push()`, `.pop()`, `.insert()`, etc.) sobre binding `let` inmutable o parámetro sin `mut`.
- **`E0501`** *(Efectos Default Deny)*: llamadas directas o transitivas a funciones con `effects [...]` (`io.*`, `fs.*`, `env.*`, `process.*`, `crypto.*`, `sys.unsafe`) o bloques `unsafe { ... }` desde funciones que no los declaran, respetando subsunción padre (e.g. `fs` cubre `fs.read`/`fs.write`).
- **`W0101`** *(Advertencia de `Result` descartado sin gestionar)*: sentencia de expresión que produce `Result<T, E>` sin vinculación ni `discard(...)` explícito (reportado como `"severity":"warning"` sin impedir código de salida `0` salvo `--deny unused-result`).

### 3.2 Interfaz CLI `veloc check`
- `veloc check [--deny unused-result] <archivo.velo>`:
  - Emite JSON RFC 8259 determinista: `{"stage":"veloc-stage1","cmd":"check","file":...,"sha256":...,"ok":<bool>,"checked_functions":<n>,"checked_exprs":<n>,"checked_decimals":<n>,"error_count":<n>,"warning_count":<n>,"diagnostics":[...]}`.
  - Devuelve código de salida `0` cuando `error_count == 0` (y `warning_count == 0` si se pasó `--deny unused-result`), y código de salida `1` si existen errores semánticos o léxico/sintácticos.
- `veloc self-check`: verifica además la suite completa del checker positivo y negativo (`E0201`, `E0301`, `E0302`, `E0303`, `E0305`, `E0306`, `E0401`, `E0501`, `W0101`).

## 4. Lanzamiento `VELO v0.6.0` y Benchmarks Reproducibles

- Elevación de versión en `[workspace.package]` (`Cargo.toml`) y en la CLI `velo` a **`0.6.0`**, conservando **`VELO_ABI_V0_4` (`0x00000400`)** sin rupturas.
- Nuevo **Benchmark 5 (`benchmarks/veloc_self_parse/`)** en `benchmarks/run_benchmarks.py` midiendo el compilador *self-hosted* `veloc` (WASM/WASI vs LLVM Nativo) al lexear, parsear y verificar código VELO real, junto con la medición completa de `v0.6.0` en `benchmarks/RESULTS.md` y `benchmarks/RESULTS.es.md`.
- Sincronización integral de documentación bilingüe (**EN + ES**): `README.{md,es.md}`, `docs/GETTING_STARTED.{md,es.md}`, `docs/LANGUAGE_TOUR.{md,es.md}`, `CHANGELOG.{md,es.md}`, `SECURITY.{md,es.md}`, `editors/README.{md,es.md}`, `benchmarks/RESULTS.{md,es.md}` y `SPECIFICATIONS/REGISTRY.md`.

## 5. Criterios de Aceptación (`AT-36a..d`)

- `AT-36a` (**Self-Checking Multi-Archivo Real**): `veloc check` compilado en **WASM/WASI y LLVM Nativo** verifica con **0 errores (`"ok":true`) y JSON bit-a-bit idéntico** `veloc/src/main.velo` (cargando transitivamente sus 7 submódulos `span`, `diag`, `token`, `lexer`, `ast`, `parser`, `checker`), `examples/decimal_exact.velo`, `examples/pqc_financial_vault.velo`, `examples/property_testing_financial.velo` y `examples/self_host_mini_compiler.velo`.
- `AT-36b` (**Casos Negativos Semánticos y Decimales en VELO Puro**): `veloc check` detecta con códigos exactos y salida `1` en ambos backends: `E0201` (variable no declarada), `E0302` (`let d: Decimal = 5` / `0.1f64` sin conversión), `E0305` (`0.1 / 0.2`), `E0306` (`Money<USD> + Money<EUR>`), `E0301` (`if 1` / retorno erróneo), `E0303` (aridad), `E0401` (reasignación a `let` inmutable o `.push` sin `mut`), `E0501` (efecto no declarado directo y transitivo) y `W0101` (`Result` descartado + `--deny unused-result`).
- `AT-36c` (**Metadatos de Lanzamiento `v0.6.0`, Formato y Documentación**): `velo --version` y `velo doctor` reportan `velo 0.6.0` con `ABI v0.4.0 (0x00000400)`; `velo fmt --check veloc/src` y `velo test veloc/src/main.velo` pasan en WASM y Nativo; `velo doc` cubre los 14 módulos de `standard_library/core` y los 8 módulos de `veloc/src`; cero `Float64` en aritmética decimal.
- `AT-36d` (**Paridad y Consistencia Bilingüe**): verificación de `benchmarks/RESULTS.{md,es.md}` `v0.6.0`, `README.{md,es.md}`, `docs/GETTING_STARTED.{md,es.md}`, `docs/LANGUAGE_TOUR.{md,es.md}`, `CHANGELOG.{md,es.md}` y `SPECIFICATIONS/REGISTRY.md`.
