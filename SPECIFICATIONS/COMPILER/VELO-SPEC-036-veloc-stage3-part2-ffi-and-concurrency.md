# VELO-SPEC-036: Compilador *Self-Hosting* `veloc` Etapa 3 (Parte 2: `extern "C"` FFI, Concurrencia Estructurada `TaskGroup<T>` y Paridad Completa del Lenguaje)

- **ID:** `VELO-SPEC-036`
- **Versión:** `0.7.0-dev`
- **Estado:** `VERIFIED`
- **Dependencias:** `VELO-ADR-007`, `VELO-SPEC-014`, `VELO-SPEC-017`, `VELO-SPEC-018`, `VELO-SPEC-019`, `VELO-SPEC-035`

## 1. Propósito

Completar la **Etapa 3 (Parte 2)** del compilador *self-hosting* **`veloc`** (100% VELO puro en `veloc/src/`), eliminando la última frontera `E0701` pendiente y alcanzando cobertura total del núcleo lingüístico de VELO:
1. **Interoperabilidad `extern "C"` FFI (`VELO-SPEC-014`, `VELO-SPEC-019`):**
   - Bloques `extern "C" { ... }` (importación de funciones externas desde el namespace WASM `"env"`) y funciones exportadas `pub extern "C" fn ...`.
   - Validación estática de ABI (`E0601` si ABI != `"C"`), tipos de frontera FFI (`E0602` permitiendo escalares Nivel 1 `Int64`/`Bool`/`Unit` y Nivel 2 `Decimal`/`#[repr(C)]` structs), y control *Default Deny* `effects [ffi.unsafe]` bajo `--profile systems` (`E0501`/`E0502`).
2. **Concurrencia Estructurada (`TaskGroup<T>`, `CancelToken`, `TaskReport<T>`, `VELO-SPEC-018`):**
   - Tipos núcleo `TaskGroup<T>` (`::new()`, `::collect_all()`, `.spawn()`, `.spawn_with_cleanup()`, `.cancel()`, `.len()`, `.run()`), `CancelToken` (`.is_cancelled()`, `.check()`) y `TaskReport<T>` (`.is_ok()`, `.is_err()`, `.results()`, `.primary_error()`, `.secondary_errors()`, `.completed_count()`, `.cancelled_count()`, `.cleanup_count()`, `.policy_name()`).
   - Métodos y operadores de `Error` (`Error::task_cancelled()`, `Error::task_failed()`, `.code()`, `==`/`!=`).
   - Efecto obligatorio *Default Deny* `effects [concurrency.task]` (`E0501`).
   - Runtime determinista cooperativo en VELO puro ([`veloc/src/codegen_rt_task.velo`](../../veloc/src/codegen_rt_task.velo)) con paridad bit-a-bit frente a Stage 0.
3. **Carga de módulos `std::*` escritos en VELO puro:**
   - Resolución automática en `veloc` (`main.velo`) para módulos puros `std::text`, `std::math`, `std::finance`, `std::hash`, `std::sha3` y `std::testing`.

## 2. Arquitectura Modular en `veloc/src/`

```text
veloc/src/
├── checker.velo          # Validación FFI (E0601/E0602/E0501/E0502), TaskGroup/CancelToken/TaskReport/Error y effects [concurrency.task]
├── ir.velo               # Lowering de extern "C" (imports/exports), Error::*, TaskGroup<T>, CancelToken y TaskReport<T> (cero E0701)
├── codegen_rt_task.velo  # [M33] Runtime WASM determinista para TaskGroup, CancelToken y TaskReport (fail_fast / collect_all / cleanups)
├── codegen_wasm.velo     # Emisión WASM de imports "env", exports C-ABI unmangled y opcodes IR_OP_TASK_* / IR_OP_ERR_CODE
└── main.velo             # Carga de módulos puros `std::*` (incl. `std::text`) y self-check actualizado sin E0701
```

## 3. Criterios de Aceptación (`AT-40a..d`)

- `AT-40a` (**Concurrencia Estructurada y `std::text`):** `veloc build` compila y ejecuta en Wasmtime con paridad bit-a-bit frente a Stage 0 `velo run` el ejemplo insignia [`examples/structured_concurrency.velo`](../../examples/structured_concurrency.velo) (incluyendo `fail_fast`, `collect_all`, `CancelToken`, *cleanups* obligatorios y errores secundarios).
- `AT-40b` (**`extern "C"` FFI Nivel 1 y Nivel 2):** `veloc build` emite `.wasm` válidos con imports `"env"` para `extern "C" { ... }` y exports sin *mangling* para `pub extern "C" fn` ([`examples/interop/level2_exports.velo`](../../examples/interop/level2_exports.velo)), verificando su ejecución directa en Wasmtime con host imports y funciones exportadas.
- `AT-40c` (**Diagnósticos Negativos FFI y Concurrencia:**) Rechazo estático correcto de `E0601` (ABI distinta de `"C"`), `E0602` (tipo inválido en frontera `extern "C"`), `E0501` (`ffi.unsafe` o `concurrency.task` omitido) y `E0502` (`ffi.unsafe` fuera de `--profile systems`), con cero errores `E0701`.
- `AT-40d` (**Punto Fijo *Self-Hosting* y Documentación Bilingüe:**) `velo fmt --check veloc/src`, pruebas unitarias puras en `veloc/src/`, `veloc2.wasm == veloc3.wasm` bajo Wasmtime, `VELO-SPEC-036` `VERIFIED`, `SPECIFICATIONS/REGISTRY.md` y documentación bilingüe (`EN`/`ES`) sin referencias personales.
