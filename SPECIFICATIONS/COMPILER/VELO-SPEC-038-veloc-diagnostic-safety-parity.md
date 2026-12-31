# VELO-SPEC-038: Paridad de Seguridad Diagnóstica entre Stage 0 y `veloc` (Arnés Diferencial y Ownership/Borrowing en VELO Puro)

- **ID:** `VELO-SPEC-038`
- **Versión:** `0.8.0-dev`
- **Estado:** `VERIFIED` (`AT-42a..d` cumplidos: el corpus diferencial de 305 programas no tiene ninguna divergencia entre Stage 0 y `veloc`)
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

Casos añadidos a `E0402`:
- `Box::into_inner` y `TaskGroup::run` mueven un receptor local.
- `*x` sobre `Box<T>` o una referencia con `T` no `Copy` se rechaza en la bajada, como hace la fase semántica de Stage 0, y `veloc check` lo expone.
- Corrección de `strip_mod_qualifier`: un literal con *turbofish* (`Pair::<String, Decimal> { .. }`) perdía el nombre del struct. La bajada fallaba y, en modo `check`, el comprobador no se ejecutaba.

### 3.2 Algoritmo implementado (`E0403`, `E0404`)

Como la IR borra los préstamos, la bajada registra **préstamos por local**, igual que la procedencia `local_borrows` de Stage 0:
- `local_loan_roots` / `local_loan_muts`: la local dueña y si el préstamo es mutable.
- Fuentes del préstamo: `&x` / `&mut x` (también sobre campos e índices); el rebanado `x[a..b]`; `as_slice` / `as_ref` (compartidos); `as_mut_slice` / `slice_mut` / `as_mut` / `alloc_bytes` / `alloc_raw` (mutables).
- El préstamo pasa a través de `?`, `unwrap` y `expect`, y de copias de una local que ya tiene uno; también a la local oculta de `for x in xs`.
- El resultado de una llamada nunca transporta préstamos, como en Stage 0.
- Los receptores de métodos `&mut self` y de los *builtins* que Stage 0 baja con `lower_mut_borrowed_base` (`push`, `pop`, `insert`, `remove`, `set`, `reset`, `alloc_bytes`…) se clasifican como préstamo mutable (`own kind 3`). Las asignaciones `x = …` se marcan como acceso de usuario.

`check_fn_borrows` (por función):
1. **Liveness hacia atrás** por CFG, a punto fijo, solo sobre las locales con préstamo (índice denso; las funciones sin préstamos se omiten).
2. **Pasada de diagnóstico.** Recorre cada bloque hacia atrás con el conjunto vivo tras cada instrucción. Un acceso de usuario al dueño `x`, mientras un préstamo sobre `x` está vivo, produce `E0403` con las reglas de la fase D de Stage 0:
   - préstamo mutable: conflicto con cualquier préstamo activo;
   - préstamo compartido: conflicto con un préstamo mutable activo;
   - movimiento de un tipo no `Copy`: conflicto con cualquier préstamo;
   - uso de un tipo `Copy`: conflicto con un préstamo mutable;
   - asignación: conflicto con cualquier préstamo.
3. **Argumentos de llamada:** `f(&mut x, &mut x)`, `f(&x, &mut x)` y `f(&mut x, x)` (el primer préstamo sigue vivo al evaluar el siguiente).

`E0404`: en un `return`, si el valor transporta un préstamo cuya dueña es una local propia de la función (no un parámetro referencia o *slice*), se rechaza.

Coste: `veloc check checker.velo` sin cambio medible (~46 ms). El *bootstrap* nativo pasa de ~397 ms a ~423 ms.

### 3.3 Declaraciones, tipos escritos y `match` (resto de brechas)

Reglas de la pasada 1b de Stage 0 portadas a `checker.velo`:
- **Tipos escritos** (`check_type_text`): en parámetros, retornos, anotaciones de `let` y tipos *turbofish* (`HashMap::<Float64, Int64>::new`).
  - `E0312`: `Box<&T>` y puntero crudo a referencia o *slice*. También `Box::new(&x)`.
  - `E0313`: clave de `HashMap` o elemento de `HashSet` que no es `String`, entero, `Bool` ni `Decimal`. La regla es conservadora: solo rechaza tipos cuya invalidez se conoce (flotantes, `Unit`, referencias, tuplas, punteros, contenedores y tipos nominales propios). Un parámetro de tipo se acepta.
- **Declaraciones** (`check_decls`):
  - `E0312`: referencias en campos de struct o en cargas de variantes (`contains_ref_type`).
  - `E0311`: ciclo nominal de tamaño infinito. Atraviesa tuplas, `Option` y `Result`, pero no `Box` ni `Vec`. Primero los structs y luego los enums.
  - `E0602`: `#[repr(C)]` con parámetros genéricos, sin campos o con un campo no FFI-safe. En `extern "C"` solo valen `Int64`, `Float64`, `Bool`, `Decimal` y structs `#[repr(C)]`.
- **Parser:** `E0602` para un atributo distinto de `repr`, un `repr(X)` con `X ≠ C` o un atributo sobre algo que no es un struct.
- **`E0310`:** exhaustividad de `match` sobre enums (también los monomorfizados), `Option`, `Result` y `Bool`. Un dominio abierto (enteros, `String`, `Decimal`, flotantes) exige `_`. Cuentan como comodín `_` y una variable de nivel superior.
- **`E0309`:**
  - en literales de struct: campo duplicado, campo desconocido y campo que falta;
  - en accesos: campo inexistente.
- **Casos aislados:**
  - `E0401`: llamar a un método `&mut self` sobre una variable inmutable;
  - `E0301`: llamar a `.run()` a través de una referencia;
  - `E0203`: tipo nominal no declarado en una firma.

Coste: `veloc check checker.velo` sigue en ~46–60 ms.

### 3.4 Paridad de códigos (cuando ambos rechazan)

- **Fases:**
  - Con errores léxicos o sintácticos, el comprobador no se ejecuta, igual que Stage 0.
  - Los diagnósticos *Default Deny* (`E0501` y `E0502`) se emiten solo si las demás comprobaciones pasan, como `check_effects` en Stage 0. Ownership se ejecuta aunque haya errores de efectos.
  - `E0502` se aplica solo a los efectos declarados: un efecto de sistemas no declarado ya es `E0501`.
  - `E0203` para un límite genérico sin trait declarado detiene la comprobación, como la monomorfización de Stage 0.
- **Parser:**
  - Numeración de Stage 0: `E0102` solo para "expected expression", `E0103` solo para "expected type expression" y `E0101` para el resto.
  - Las cadenas de métodos pueden continuar en la línea siguiente empezando por `.`.
  - `.discard()` es válido como nombre de método.
  - `x.0.1` llega del lexer como literal decimal y se divide en dos índices de tupla.
  - La precedencia sigue `infix_op` de Stage 0: los operadores de bits (`|`, `^`, `&`) van antes que las comparaciones.
- **Literales:**
  - `E0308` para un entero que no cabe en su tipo. `-128` cuenta como un solo literal negativo.
  - `E0308` para un decimal que no cabe exactamente en `Decimal<P, S>`.
  - `E0307` para parámetros `Decimal<P, S>` no válidos.
  - El límite de 38 dígitos de un decimal se aplica después de quitar, sin pérdida, los ceros fraccionarios finales.
- **Inferencia (`E0301`):** `let x = Vec::new()`, `HashSet::new()`, `HashMap::new()`, `TaskGroup::new()` y `[]` sin anotación ni *turbofish*. Una anotación que no se puede resolver deja al inicializador sin tipo esperado.
- **Duplicados:** junto al `E0322`, cada método de la implementación duplicada recibe un `E0202`.
- **`Self`:** se sustituye por el tipo destino en el retorno de los métodos de `impl` y en la comparación con la firma del trait.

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
| 2026-12-30 | `E0403` (10 programas), `E0404` (5) y los 4 `E0402` restantes (`Box::into_inner`, `*Box<T>` no `Copy`, *turbofish*, `TaskGroup::run`); 0 falsos positivos | 77 divergencias |
| 2026-12-30 | Las 26 brechas restantes (`E0310` ×6, `E0311` ×4, `E0312` ×4, `E0602` ×3, `E0309` ×3, `E0313` ×3, `E0301` ×2, `E0401`, `E0203`); 0 falsos positivos; `AT-42c` cumplido | 52 divergencias (0 brechas) |
| 2026-12-30 | Paridad de fases y códigos (§3.4): parser, efectos diferidos, literales, inferencia, `E0202`, `Self`; los 6 rechazos solo de `veloc` eran fallos del parser o del comprobador y quedan corregidos | **0 divergencias** |

La línea base `tests/differential/divergences.tsv` está vacía. Cualquier divergencia nueva hace fallar `differential_diagnostics`.
