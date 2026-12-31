# VELO-SPEC-038: Paridad de Seguridad Diagnóstica entre Stage 0 y `veloc` (Arnés Diferencial y Ownership/Borrowing en VELO Puro)

- **ID:** `VELO-SPEC-038`
- **Versión:** `0.8.0-dev`
- **Estado:** `SPECIFIED` (implementación parcial: `E0402` y `E0309`; `E0403`/`E0404` y demás brechas pendientes)
- **Dependencias:** `VELO-SPEC-008` (ownership/borrowing), `VELO-SPEC-011` (`match` exhaustivo), `VELO-SPEC-012` (módulos), `VELO-SPEC-032`, `VELO-SPEC-037`

## 1. Propósito

Antes de que `veloc` reemplace a Stage 0 como compilador por defecto (Hito M37), **`veloc` debe rechazar todo programa que Stage 0 rechaza**. Un compilador *self-hosting* que acepta programas inválidos rompe las garantías de seguridad de memoria, exhaustividad y *Default Deny* del lenguaje.

Hito M35:
1. **Arnés diferencial con trinquete** (*ratchet*): compara los códigos de error de Stage 0 y `veloc` sobre un corpus amplio y fija las divergencias en una línea base versionada que solo puede decrecer.
2. **Comprobador de ownership/borrowing en VELO puro** (`veloc/src/ownership.velo`): `E0402` (uso tras movimiento), `E0403` (aliasing XOR mutabilidad con NLL) y `E0404` (referencia colgante).
3. **Cierre de las brechas restantes** que el arnés mide, priorizando las de seguridad.

## 2. Arnés Diferencial (implementado)

- **Corpus (304 programas):** `tests/differential/corpus/` (247 programas válidos e inválidos extraídos de las suites de Stage 0 por `tests/differential/generate_corpus.py`), `examples/`, `benchmarks/`, `veloc/src/` y los módulos `standard_library/core/` sin intrínsecos `__velo_*`.
- **Prueba:** `tests/integration/differential_diagnostics.rs` ejecuta Stage 0 en proceso (`velo_driver::check_file`, reintento con `--profile systems` ante `E0502`) y `veloc check` compilado a LLVM Nativo, y compara el **conjunto de códigos de error**.
- **Trinquete:** `tests/differential/divergences.tsv` fija las divergencias. La prueba falla si aparece una divergencia nueva **o** si una fijada desaparece sin volver a fijar la base (`VELO_BLESS=1`), de modo que cada avance queda registrado explícitamente.

### 2.1 Línea base inicial (M35, antes de cualquier corrección)

| Categoría | Programas |
|---|---:|
| Coinciden exactamente | 197 |
| **Brecha de seguridad** — Stage 0 rechaza, `veloc` acepta | **56** |
| Programas con error de sintaxis (numeración `E0102`/`E0103` en EOF y análisis semántico tras error de parseo) | 36 |
| Ambos rechazan con códigos distintos | 11 |
| **Falso positivo** — válido en Stage 0, `veloc` rechaza (p. ej. cadenas de métodos con `.` al inicio de línea) | 4 |

Códigos que `veloc` no emite cuando Stage 0 sí: `E0402` (14), `E0403` (10), `E0310` (6), `E0404` (5), `E0311` (4), `E0312` (4), `E0309` (4), `E0313` (3), `E0602` (3), `E0308` (2), `E0203` (2), `E0202` (2), `E0301` (2), `E0307` (1), `E0401` (1).

## 3. Diseño del Comprobador de Ownership en `veloc`

La IR de `veloc` (`ir.velo`) **borra los préstamos** (`&x` se baja como un `LOCAL_GET` ordinario), no tiene tipo referencia (`&String` se representa como `String`) y no conserva spans por instrucción ni nombres de locales. Portar `compiler/ownership` sin cambios produciría falsos positivos (p. ej. `E0402` al usar dos veces un parámetro `&String`).

Se añaden a `IrModule` **tablas laterales** que el generador WASM ignora, de modo que los binarios emitidos no cambian:

| Tabla | Contenido |
|---|---|
| `inst_lines`, `inst_cols` | Posición de origen de cada instrucción (para diagnósticos) |
| `local_names` | Nombre de cada local |
| `local_ref_kinds` | `0` dueño, `1` `&T`, `2` `&mut T` (tipo declarado, `&x`/`&mut x`, `as_mut_slice()`/`as_mut()` o copia de otra referencia) |
| `param_ref_kinds` | Igual que `local_ref_kinds` para cada parámetro de función (detecta receptores `self` por valor) |
| `inst_own_kinds` | Clasifica cada `LOCAL_GET`: `0` interno del compilador, `1` movimiento, `2` préstamo `&`, `3` préstamo `&mut` |

Contextos de préstamo (igual que `lower_borrowed_base` de Stage 0): operandos de `&`/`&mut`/`*`, base de campo, índice, *slice* y `.N` de tupla, colección de `for`, operandos de operadores binarios, receptores de método (salvo métodos de usuario con `self` por valor, que mueven), primer argumento de `get`/`contains`/`contains_key`/`remove`/`starts_with`/`ends_with`/`split`, argumento de `Decimal::parse`/`Int64::parse` y bases de asignación a campo/índice. Las capturas de *closures* mueven.

`veloc/src/ownership.velo` reproduce las cuatro fases de Stage 0 sobre esas tablas: (A) procedencia de préstamos a punto fijo y `E0404`; (B) *liveness* hacia atrás por CFG (NLL); (C) estado de movimiento hacia adelante con *join* en bifurcaciones y bucles; (D) pasada única de diagnóstico `E0402`/`E0403`. Las reglas de "copia" siguen `IrModule::is_type_copy` de Stage 0, con `&T` copiable y `&mut T` no copiable. `veloc check` pasa a ejecutar también la bajada a IR y el comprobador cuando no hay errores previos, igual que `velo check`.

### 3.1 Algoritmo implementado (`E0402`)

Por función: solo se siguen las locales no `Copy` (índice denso); predecesores en formato CSR; alcanzabilidad por DFS; punto fijo hacia adelante con lista de trabajo (`Moved` > `Owned` > `Uninit` en el *join*); una pasada final de diagnóstico. Coste lineal en la práctica: `veloc` nativo compilándose a sí mismo pasa de 45 s (versión ingenua con recorrido de todas las aristas por bloque y local) a 0,34 s, igual que sin el comprobador.

`veloc check` baja a IR y ejecuta el comprobador cuando el verificador de tipos no encontró errores; también expone `E0309` (índice de tupla fuera de rango) detectado durante la bajada, en lugar de abortar.

## 4. Criterios de Aceptación (`AT-42a..d`)

- `AT-42a` (**Arnés diferencial**): `differential_diagnostics` pasa con la línea base fijada; el corpus tiene más de 250 programas.
- `AT-42b` (**Ownership**): cero divergencias `E0402`/`E0403`/`E0404` en el corpus, cero falsos positivos nuevos y casos de `tests/memory/ownership_acceptance.rs` rechazados con el mismo código por `veloc`.
- `AT-42c` (**Brechas de seguridad**): cero programas en la categoría "Stage 0 rechaza, `veloc` acepta".
- `AT-42d` (**No regresión**): `veloc2.wasm == veloc3.wasm`, los binarios `.wasm` de los ejemplos no cambian por las tablas laterales, y la suite completa del workspace pasa.

## 5. Avance

| Fecha | Cambio | Línea base diferencial |
|---|---|---:|
| Inicio M35 | Arnés y corpus | 107 divergencias |
| 2026-12-30 | `E0402` en `veloc` (10 programas resueltos, 0 falsos positivos) y `E0309` en tuplas | 96 divergencias |

Pendiente: 4 casos de `E0402` (movimientos a través de `Box`, *mut slices* duplicados, genéricos monomorfizados y `TaskGroup`), `E0403`, `E0404` y el resto de brechas de la sección 2.1.
