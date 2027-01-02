# VELO-SPEC-018: Concurrencia Estructurada (`TaskGroup<T>`, `CancelToken`, `TaskReport<T>`) (`v0.3.0`)

- **ID:** `VELO-SPEC-018`
- **Versión:** `0.3.0`
- **Estado:** `VERIFIED`
- **Dependencias:** `VELO-ADR-007`, `VELO-SPEC-003`, `VELO-SPEC-006`, `VELO-SPEC-008`, `VELO-SPEC-013`, `VELO-SPEC-016`

## 1. Propósito

Especificar el modelo de concurrencia estructurada de VELO (`TaskGroup<T>`, `CancelToken`, `TaskReport<T>`) y el componente modular `runtime/task` (`velo-rt-task`, `#![no_std]`), implementando las decisiones semánticas obligatorias:

1. **Concurrencia estructurada:** ninguna tarea puede escapar o sobrevivir al ámbito de su `TaskGroup<T>`.
2. **Política `fail_fast` por defecto:** `TaskGroup::<T>::new()` cancela tareas hermanas ante el primer fallo no recuperado (con alternativa explícita `TaskGroup::<T>::collect_all()`).
3. **Cancelación cooperativa y de hermanas (`CancelToken`):** propagación inmediata de cancelación con código `AbiStatus::TaskCancelled (11)`.
4. **Espera de limpieza y preservación de errores secundarios:** `spawn_with_cleanup` ejecuta obligatoriamente todos los *hooks* de limpieza antes de que `run()` retorne, preservando todos los errores secundarios en `TaskReport<T>`.
5. **Sin reversión automática de efectos externos:** la cancelación detiene tareas pendientes/cooperativas pero nunca revierte automáticamente efectos ya ejecutados; toda compensación debe ser explícita en los manejadores de limpieza.

## 2. Efecto Obligatorio *Default Deny* (`concurrency.task`)

- Crear, agregar tareas, cancelar o ejecutar un `TaskGroup<T>` requiere el efecto **`concurrency.task`** (o el efecto padre `concurrency`).
- Omitir `effects [concurrency.task]` en la función directa o en cualquier llamador transitivo produce **`E0501`** (*Default Deny*).
- `concurrency.task` está habilitado en los tres perfiles (`easy`, `pro`, `systems`).

## 3. API y Tipos del Núcleo

### 3.1 `Error` (Códigos Explícitos)
- `Error::from_code(code: Int64) -> Error`
- `Error::task_cancelled() -> Error` (`AbiStatus::TaskCancelled = 11`)
- `Error::task_failed() -> Error` (`AbiStatus::TaskFailed = 12`)
- `err.code() -> Int64`
- Operadores `==` y `!=` sobre `Error`.

### 3.2 `CancelToken` (Tipo `Copy`)
- `token.is_cancelled() -> Bool`: retorna `true` si el grupo fue cancelado.
- `token.check() -> Result<Unit, Error>`: retorna `Ok(())` si está activo o `Err(Error::task_cancelled())` (`AbiStatus::TaskCancelled = 11`) si está cancelado.

### 3.3 `TaskGroup<T>` (Tipo `Move`)
- `TaskGroup::<T>::new() -> TaskGroup<T>`: crea un grupo con política por defecto **`fail_fast`** (requiere `effects [concurrency.task]`).
- `TaskGroup::<T>::collect_all() -> TaskGroup<T>`: crea un grupo con política explícita **`collect_all`** (requiere `effects [concurrency.task]`).
- `g.spawn(work: fn(CancelToken) -> Result<T, Error>) -> Unit`: agrega una tarea al grupo (requiere `g` mutable `E0401`/`E0403` y `effects [concurrency.task]`).
- `g.spawn_with_cleanup(work: fn(CancelToken) -> Result<T, Error>, cleanup: fn() -> Result<Unit, Error>) -> Unit`: agrega una tarea con *hook* obligatorio de limpieza (requiere `g` mutable y `effects [concurrency.task]`).
- `g.cancel() -> Unit`: marca el `CancelToken` del grupo como cancelado (requiere `g` mutable y `effects [concurrency.task]`).
- `g.len() -> Int64`: número de tareas registradas.
- `g.run() -> TaskReport<T>`: consume (mueve) `g` (`E0402` si se reutiliza después), ejecuta el grupo hasta completar todas las tareas activas y esperar todos los *hooks* de limpieza, y retorna `TaskReport<T>` (requiere `effects [concurrency.task]`).

### 3.4 `TaskReport<T>` (Tipo `Move`)
- `report.is_ok() -> Bool` / `report.is_err() -> Bool`
- `report.results() -> Result<Vec<T>, Error>`: retorna `Ok(Vec<T>)` en orden determinista de registro si todas las tareas y limpiezas tuvieron éxito, o `Err(primary_error)` si ocurrió algún fallo.
- `report.primary_error() -> Option<Error>`
- `report.secondary_errors() -> Vec<Error>`: lista determinista de todos los errores secundarios (fallos adicionales de tareas hermanas o de *hooks* de limpieza).
- `report.completed_count() -> Int64`
- `report.cancelled_count() -> Int64`
- `report.cleanup_count() -> Int64`
- `report.policy_name() -> String` (`"fail_fast"` o `"collect_all"`)

## 4. Modelo de Ejecución y Paridad (`v0.3.0`)

- En `v0.3.0`, tanto el backend **WebAssembly/WASI** como **LLVM Nativo** ejecutan la máquina de estados estructurada determinista de `TaskGroup<T>` con planificación cooperativa sobre `VELO IR` + `CancelToken` compartido, garantizando **paridad bit-a-bit** de resultados, conteos de cancelación, limpiezas y errores secundarios sin condiciones de carrera ni falsas garantías.
- El crate modular `#![no_std]` `runtime/task` (`velo-rt-task`, `unsafe_code = "forbid"`) define formalmente `TaskPolicy`, `TaskState`, `TaskOutcome` y la máquina de transiciones base del runtime de tareas para su evolución multi-hilo nativa en `v0.4.0`.
- Desde `v0.10.0`, el código nativo ejecuta en paralelo las tareas sin efectos, con el mismo resultado (`VELO-SPEC-049`).
