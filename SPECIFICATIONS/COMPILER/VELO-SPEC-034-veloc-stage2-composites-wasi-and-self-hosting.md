# VELO-SPEC-034: Compilador *Self-Hosting* `veloc` Etapa 2 (Parte 2: Tipos Compuestos, Colecciones, Enteros de Ancho Fijo, WASI OS/I/O, Módulos Multi-Archivo y Bootstrap Completo en VELO Puro)

- **ID:** `VELO-SPEC-034`
- **Versión:** `0.7.0-dev`
- **Estado:** `VERIFIED`
- **Dependencias:** `VELO-SPEC-004`, `VELO-SPEC-005`, `VELO-SPEC-007`, `VELO-SPEC-014`, `VELO-SPEC-017`, `VELO-SPEC-018`, `VELO-SPEC-020`, `VELO-SPEC-021`, `VELO-SPEC-022`, `VELO-SPEC-031`, `VELO-SPEC-032`, `VELO-SPEC-033`

## 1. Propósito

Completar la **Etapa 2 (Parte 2)** del compilador *self-hosting* **`veloc`** en 100% VELO puro para que compile programas completos con tipos definidos por el usuario, colecciones dinámicas, múltiples módulos, biblioteca estándar (`std::fs`, `std::io`, `std::env`, `std::process`, `std::hash`) y se **autocompile a sí mismo hasta alcanzar punto fijo determinista (`veloc2.wasm == veloc3.wasm`)** bajo Wasmtime.

## 2. Arquitectura Modular en `veloc/src/`

```text
veloc/src/
├── span.velo             # Spans y LineIndex (M28)
├── diag.velo             # Diagnósticos E/W y JSON RFC 8259 (M28–M29)
├── token.velo            # Léxico y TokenStream SoA (M28)
├── lexer.velo            # Lexer VELO-SPEC-001 (M28)
├── ast.velo              # AST en arena (+ metadatos de patrones match / struct literals M31)
├── parser.velo           # Parser Pratt + descenso recursivo (M28–M31)
├── checker.velo          # Verificador estático, decimal, mutabilidad y efectos (M29–M31)
├── ir.velo               # VELO IR tipada completa + multi-módulo + verify_ir + lowering M31
├── wasm_bin.velo         # Codificador binario WebAssembly 1.0 (+ ops carga/almacén sub-palabra M31)
├── codegen_rt_col.velo   # [M31] Runtime WASM de colecciones, String, Option, HashMap, HashSet, enteros fijos
├── codegen_rt_wasi.velo  # [M31] Runtime WASM modular WASI Preview 1 (FS, Env, Stdin, Stderr, Default Deny)
├── codegen_wasm.velo     # Backend VELO IR -> .wasm WASI integrando Decimal128/BigU512 + col + WASI
└── main.velo             # CLI: self-check, lex, parse, check, emit-ir, build (carga deps + std::hash)
```

## 3. Contratos Técnicos

### 3.1 Extensiones AST y Parser (`ast.velo`, `parser.velo`)
- **Metadatos de patrones `match` (`arm_pat_slots`, `arm_pat_tags`):** preservación aditiva de etiquetas por brazo (`"_"`, `"lit:<val>"`, `"str:<txt>"`, `"bool:<t|f>"`, `"ctor:<EnumOrCtor>"`, `"var:<ident>"`) además de las vinculaciones en `arm_bind_*`.
- **Orden nominal en `EXPR_STRUCT_LIT`:** registro de nombres de campo en `expr_ops` separados por coma para mapear literales de `struct` aunque se escriban en distinto orden al de su declaración.

### 3.2 Tipos IR, Layouts en Memoria Lineal y Verificador (`ir.velo`)
- **Enteros de ancho fijo:** `Int8`, `UInt8`, `Int16`, `UInt16`, `Int32`, `UInt32`, `Int64`, `UInt64` con overflow verificado (`ABI_OVERFLOW`), operaciones `.wrapping_add/sub/mul`, `.rotate_left/right`, conversiones explícitas `from_*`, `try_from_*`, `.wrapping_to_*`, `as`, `Int64::MIN`, `Int64::parse`, `Decimal::parse`.
- **Layouts deterministas en memoria lineal WASM:**
  - `struct` (`IR_TY_STRUCT`) y tuplas (`IR_TY_TUPLE`): puntero `i32` a slots uniformes de 8 bytes (`offset = index * 8`), soportando `&T`, `&mut T`, acceso/asignación de campos y tuplas encadenadas (`.0.1`).
  - `enum` (`IR_TY_ENUM`): puntero `i32` a `[tag: i64 @ +0, payload_0: 8B @ +8, ...]`.
  - `Option<T>` (`IR_TY_OPTION`): puntero `i32` a caja de 16 bytes `[tag: i32 (0=None,1=Some), pad: i32, val: i64]`, con `.is_some()`, `.is_none()`, `.unwrap()` (`ABI_UNWRAP_NONE = 10`), `.unwrap_or()`.
  - `Vec<T>` y `Bytes` (`IR_TY_VEC`): puntero `i32` a cabecera `[data_ptr: i32, len: i32, cap: i32, elem_sz: i32]`, donde `Vec<UInt8>` / `Bytes` usa `elem_sz = 1` contiguo y el resto de tipos usa `elem_sz = 8`, con verificación de límites (`ABI_INDEX_OOB = 9`), `.push()`, `.pop()`, `.get()`, `v[i]`, `v[i] = x`, `.as_slice()`, `.as_mut_slice()`, `[a, b, ...]` y bucles `for x in col`.
  - `&[T]` y `&mut [T]` (`IR_TY_SLICE`): puntero `i32` a `[data_ptr: i32, len: i32, elem_sz: i32]` compartiendo buffer sin copia y respetando asignación indexada mutable.
  - `HashMap<K, V>` (`IR_TY_MAP`) y `HashSet<T>` (`IR_TY_SET`): tabla hash FNV-1a de 64 bits con direccionamiento abierto y preservación del orden de inserción (compartida en `codegen_rt_col.velo`), soportando claves `String`, enteros, `Bool` y `Decimal`.
- **`verify_ir`:** amplía validación estricta (`E0901`) a tablas de structs, enums, tuplas, mapas/sets y todas las nuevas instrucciones de campos, índices, slices, `Option` y WASI.
- **Frontera explícita (`E0701`):** *closures* (`|x| ...`), declaraciones `trait`, `extern "C"` y bloques `unsafe` permanecen rechazados explícitamente con `E0701` para etapas posteriores.

### 3.3 WASI Preview 1 Modular y Carga Multi-Archivo (`codegen_rt_wasi.velo`, `main.velo`)
- Emisión modular fiel a `VELO-SPEC-022`: módulos sin operaciones OS conservan exclusivamente `fd_write` y `proc_exit`; módulos que invocan `std::fs`, `std::io`, `std::env` o `std::process::exit` añaden únicamente los imports WASI necesarios (`fd_read`, `fd_close`, `fd_prestat_get`, `fd_prestat_dir_name`, `path_open`, `args_sizes_get`, `args_get`, `environ_sizes_get`, `environ_get`) respetando `__VELO_SANDBOX` *Default Deny* (`PermissionDenied = 14`).
- `lower_and_verify_ir_with_deps` baja dependencias locales locales transitivas más `std::hash` (`standard_library/core/hash.velo` compilado en VELO puro).
- Memoria lineal WASM dimensionada dinámicamente tras el internado de datos estáticos (`heap_start = align16(pool.next_offset)`).

## 4. Criterios de Aceptación (`AT-38a..d`)

- `AT-38a` (**Pruebas Puras, Formato & `veloc check`**): `velo fmt --check veloc/src`, pruebas unitarias puras en `veloc/src/` y `veloc check` sobre los **13/13** módulos `veloc/src/*.velo` pasan con 0 errores y paridad WASM vs Nativo.
- `AT-38b` (**Compilación Real de Tipos Compuestos, Colecciones, WASI y `std::hash`**): `veloc build` compila programas con `struct` + `impl`, `enum` + `match`, `Vec<T>`, `Bytes`, `&[T]`/`&mut [T]`, `HashMap`/`HashSet`, `Option`, tuplas, enteros fijos, `std::hash::sha256_hex`, `std::fs` y `std::env`, ejecutando bajo Wasmtime con paridad exacta frente a Stage 0 (`velo run`) y respetando *Default Deny*.
- `AT-38c` (**Bootstrap *Fixed-Point* Real `veloc2.wasm == veloc3.wasm`**):
  1. `veloc` (Etapa 2 construida por Stage 0) compila `veloc/src/main.velo` produciendo **`veloc2.wasm`**.
  2. **`veloc2.wasm`** ejecutándose directamente en Wasmtime autocompila `veloc/src/main.velo` produciendo **`veloc3.wasm`**.
  3. **`sha256(veloc2.wasm) == sha256(veloc3.wasm)`** (punto fijo binario exacto bit a bit) y `veloc2.wasm` pasa `self-check`, `check` y compilación de ejemplos reales.
- `AT-38d` (**Higiene, Especificación y Documentación**): `VELO-SPEC-034` en estado `VERIFIED`, `SPECIFICATIONS/REGISTRY.md`, `README.{md,es.md}`, `docs/{GETTING_STARTED,LANGUAGE_TOUR}.{md,es.md}`, `CHANGELOG.{md,es.md}` actualizados y cero apariciones de referencias personales.
