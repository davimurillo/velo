<p align="center">
  <img src="docs/assets/velo-logo.jpg" alt="Logo del Lenguaje de Programación VELO" width="200" />
</p>

# Registro de Cambios — VELO (*Lenguaje Versátil de Ingeniería y Operaciones*)

> 🌐 **Idioma / Language:** [English (`CHANGELOG.md`)](CHANGELOG.md) | **Español**

---

## `v0.10.0` (en desarrollo)

### Memoria Liberada Durante los Bucles en WASM (`VELO-SPEC-045`)
- Un bucle largo libera lo que crearon sus vueltas anteriores y conserva solo lo que sigue en uso. Un programa de 3 millones de vueltas con `Result`, `struct` y textos pasa de `251 MB` a `9 MB`, en el mismo tiempo. Cabe en `1 MB` de memoria WASM. Los bucles que crean muchas listas grandes con `push` tardan un 9 % más, y usan `11 MB` en vez de `380 MB`.
- No se aplica si el bucle modifica un `HashMap` que sigue en uso o guarda textos o elementos a través de un parámetro `&mut`.

### Corregido: Copias que Cambiaban el Original (`VELO-SPEC-046`)
- En WASM, modificar una `struct` o tupla obtenida de un `Result` con `unwrap()` o `?` cambiaba también el valor guardado en el `Result`. El código nativo era correcto.
- El compilador `veloc` tenía el mismo fallo con casi cualquier copia: variables, campos, `Vec`, `HashMap`, `Option`, parámetros y closures. Ahora los tres generadores dan el mismo resultado.

### Un Solo Dueño por Colección (`VELO-SPEC-047`)
- **Cambio de comportamiento:** algunos programas dejan de compilar. `let mut fila = tabla[0]` seguido de `tabla` daba dos variables que compartían el mismo `Vec`: cambiar una cambiaba la otra. Ahora es un error (`E0402` o `E0403`) que sugiere qué escribir. Leer (`let fila = tabla[0]`) sigue sin copiar nada.
- Nuevo `.clone()` para obtener una copia independiente de cualquier valor: `Vec`, `HashMap`, `HashSet`, `Box`, `Option`, `Result`, `struct`, `enum` y tuplas.
- Los elementos se pueden cambiar en su sitio: `tabla[0].push(5)`, `pedidos[i].lineas.push(x)` y `&mut tabla[0]`.
- La regla se comprueba al compilar. No añade trabajo al ejecutar el programa.

### Memoria Liberada en Nativo (`VELO-SPEC-048`)
- Los programas nativos liberan memoria al terminar cada función y durante los bucles largos, como WASM. 200.000 copias de una lista pasan de `4 GB` a `2 MB` y van 10 veces más rápido; 3 millones de textos pasan de `98 MB` a `2 MB`, un 40 % más rápido. `veloc` nativo se compila a sí mismo con `222 MB` en vez de `1.486 MB`, un 20 % más rápido.
- No se aplica a los bucles que modifican un `HashMap` que sigue en uso, a los closures ni al código externo, ni a los programas que exportan funciones a C.

### Varios Hilos en Nativo (`VELO-SPEC-049`)
- Los programas nativos reparten entre los núcleos las llamadas de `.map`, `.filter` y `TaskGroup` cuando eso ahorra tiempo, sin cambiar el programa. Con 12 núcleos, un `.map` con cálculos y textos pasa de `669 ms` a `72 ms`, y un grupo de 40 tareas de `406 ms` a `58 ms`.
- El resultado es siempre el de un solo hilo: mismo orden, mismos errores y mismas cancelaciones. Las funciones con efectos, o que modifican lo que capturaron, van en un solo hilo.
- El trabajo pequeño no se reparte, y un programa que nunca reparte no va más lento. `VELO_THREADS=n` fija el máximo; `VELO_THREADS=1` lo desactiva.
- WASM sigue usando un hilo.

### Archivos, Textos y Dispositivos sin Copias de Más (`VELO-SPEC-050`)
- Los programas existentes hacen menos trabajo. En nativo, con un archivo de `73 MB`, `read_to_string` pasa de `44 ms` y `293 MB` a `21 ms` y `74 MB`, y separarlo en 3 millones de líneas, de `309 ms` a `64 ms`. En WASM, de `170 ms` a `61 ms` y de `340 ms` a `121 ms`.
- Nuevo en `std::fs`: `open_read`, `create` y `append` trabajan por partes, así que un archivo de cualquier tamaño necesita poca memoria. Leer esos 3 millones de líneas una a una usa `2 MB`. También sirven para dispositivos y tuberías, que entregan los datos según llegan.
- Nuevo `std::io::output()`, que agrupa escrituras pequeñas. Escribir un millón de líneas en un archivo pasa de `1.576 ms` con `print` a `27 ms`. Lo pendiente se pierde si el programa termina sin `flush` ni `close`; `print` sigue escribiendo cada línea al momento.
- `veloc` todavía no tiene las funciones nuevas.

### Listas más Rápidas en Nativo
- Leer y cambiar elementos de una lista necesita menos instrucciones. `veloc` nativo se compila a sí mismo un 15 % más rápido. Un bucle que solo hace `push` en una lista de listas tarda un 4 % más.

### Corregido
- En nativo, las lecturas y escrituras repetidas con un puntero podían desaparecer. Ahora ocurren todas y en orden, como necesitan los dispositivos.
- En nativo, un bucle con millones de `String::from_utf8` o de operaciones con archivos agotaba la pila y fallaba.
- `let mut r = &x` permitía cambiar `x` aunque fuera inmutable. Ahora es `E0401`.
- Los programas con `Decimal` se compilaban cada vez a un archivo distinto, aunque equivalente. Ahora el mismo programa da siempre el mismo archivo.
- El compilador no terminaba nunca si una variable se movía en varios sitios dentro de bucles anidados.

## `v0.9.0`

### `Decimal` Desempaquetado en WASM (`VELO-SPEC-041`)
- Los `Decimal` intermedios en WASM viven en registros y no en memoria: la contabilidad de 5 millones pasa de `195 ms` a `23 ms`, y de `489 MB` a `9 MB`. Los resultados nunca cambian: lo que sale del rango rápido lo vuelve a ejecutar el motor exacto.
- Las constantes `Decimal` son datos estáticos y ya no reservan memoria.

### Memoria Liberada al Volver de Cada Llamada en WASM (`VELO-SPEC-042`)
- Una función sin parámetros `&mut` libera al terminar lo que reservó, salvo su resultado. 30 millones de llamadas con `Decimal` agotaban la memoria; ahora usan `18 MB`.

### Cuotas Exactas y `std::finance` más Seguro
- Nueva `split_exact(total, count, scale)`: cuotas que siempre suman el total (`100.00` en 3 es `33.34, 33.33, 33.33`). `split_installment` devuelve una sola cuota redondeada, y 3 × `33.33` pierde un centavo.
- Nuevas `compute_tax_scaled` y `apply_discount_scaled`, que permiten elegir los decimales (0 para JPY, 3 para KWD).
- **Cambio de comportamiento:** `compute_tax` y `apply_discount` redondean primero `amount` a la escala, así que `net + tax == gross` sin decimales de más. Los impuestos negativos, los descuentos fuera de `0..=1` y las cuotas negativas devuelven ahora `Err`.

### `std::math` Genérico y CSV con Comillas
- `abs`, `min`, `max` y `clamp` sirven para cualquier tipo numérico. `abs_i64`, `min_dec` y los demás nombres con tipo siguen funcionando.
- `split_csv_line` y `parse_decimal_csv` entienden comillas: `a,"b,c",d` tiene 3 campos, no 4.

### Números a Texto, Más Matemáticas y `std::random` (`VELO-SPEC-043`)
- `n.to_string()` para enteros, `Decimal` y `Bool`, con el mismo texto que `print`.
- `std::math`: `sqrt`, `pow`, `pow_rounded`, `pow_i64`, `floor`, `ceil`, `trunc`, `sign`, `gcd`, `lcm`, `sum` y `average`.
- Trigonometría sin coma flotante: `PI`, `sin`, `cos`, `tan`, `deg` y `rad`, con hasta 20 decimales.
- Nuevo `std::random`: `random_int(1, 6)`, `shuffle`, `choice` y un generador `Random` repetible con semilla. No está pensado para secretos.
- `T` se infiere en los parámetros `&[T]`; y en los campos de tupla como `abs(pair.1)`; ya no hace falta `f::<Int64>(...)`.

### Más Funciones de Texto en `std::text`
- `replace`, `index_of`, `substring`, `repeat`, `pad_left`, `pad_right` y `char_count`, seguras con tildes y emojis.
- `format_thousands(1234.50)` da `1,234.50`, y `format_number(x, ".", ",")` da `1.234,50`.

### Fechas y Hora: `std::time` (`VELO-SPEC-044`)
- `Date` valida fechas y calcula vencimientos, días entre fechas y días de la semana. El 31 de enero más un mes es el último día de febrero.
- `now()` y `today()` dan la hora UTC actual. Exigen el nuevo efecto `clock.read` y `--allow-clock`.

### Corregido
- Los métodos de enteros como `wrapping_add` fallaban con `E0901` a través de una referencia (`&Int64`).
- **Resultados `Decimal` erróneos en nativo `v0.8.0`:** sumar o restar valores cuyas escalas difieren en 20 dígitos o más podía fallar sin aviso (`0.01 + 0.000000000000000000000000000002`), y un producto con más de 38 decimales podía devolver un valor erróneo como `0` en lugar de un error. WASM no estaba afectado. Vuelve a compilar los programas creados con `velo build --target native`.
- `veloc` confundía funciones genéricas con el mismo nombre en módulos distintos y podía llamar a la equivocada sin avisar. Ahora cada módulo resuelve primero la suya.
- `DecimalError::<Variante>` se compilaba con el código `0`; ahora lleva su código real (`InvalidFormat` es `5`). Las variantes desconocidas de `DecimalError` se rechazan con `E0201`, y `veloc` rechaza también las de `RoundingMode`.
- Los bucles `Decimal` largos en WASM podían agotar la memoria y abortar (por ejemplo, una contabilidad de 30 millones de iteraciones). Ahora usan memoria constante mientras los intermedios quepan en `±(2^62 − 1)` unidades de su escala.

## `v0.8.0`

### Instalador de un Comando y Releases Binarias (`VELO-SPEC-040`)
- [`install.sh`](install.sh) instala VELO en `~/.velo` sin `sudo` y verifica el SHA-256 de la descarga. Después, `velo new`, `velo run` y `velo test` funcionan sin Rust ni un `wasmtime` aparte.
- Paquetes listos para macOS (Apple Silicon, Intel) y Linux con glibc (x86_64, ARM64), que el workflow [`release`](.github/workflows/release.yml) compila, prueba y publica. Incluyen el ejecutor WASI y el runtime nativo, que `velo` encuentra junto a su propia instalación.
- `velo doctor` explica cómo resolver cada componente que falte.

### Paridad de Seguridad Diagnóstica Stage 0 ↔ `veloc` (M35, `VELO-SPEC-038`)
- Comprobador de ownership y borrowing en VELO puro ([`veloc/src/ownership.velo`](veloc/src/ownership.velo)): `E0402`, `E0403` y `E0404`.
- Cero divergencias entre Stage 0 y `veloc` en un corpus diferencial de 305 programas, vigilado por una prueba con trinquete.

### Motor `Decimal` Nativo en Línea (`VELO-SPEC-039`)
- Caminos rápidos en línea para `+`, `-`, `*`, comparaciones y `div_round`, especializados por escala, con vuelta al motor exacto sin cambiar nunca el resultado. Acceso a `Vec` y slices en línea.
- Runtime nativo sin pánicos: un `hello world` nativo ocupa `~33 KB` y arranca tan rápido como C. Mediciones en [`benchmarks/RESULTS.es.md`](benchmarks/RESULTS.es.md).

### Corregido
- La suma y la resta nativas de `Decimal` podían perder ceros finales de la escala al alinear operandos por encima de 38 dígitos (`...001` en lugar de `...001.00`). El valor numérico era correcto; ahora coincide con WASM.

La ABI `VELO_ABI_V0_4` (`0x0000_0400`) no cambia.

## `v0.7.0` (Verificado — Hitos M30–M34)

### M34 — Lanzamiento `VELO v0.7.0`: Compilador *Self-Hosting* `veloc` Completo y Benchmark de Bootstrap (`VELO-SPEC-037`)
- Publicó **VELO `v0.7.0`**: el workspace (`Cargo.toml`) y [`veloc/velo.toml`](veloc/velo.toml) pasan a `0.7.0`; `velo --version`, `velo doctor`, `velo doc` y `velo lsp` reportan `0.7.0`. La ABI `VELO_ABI_V0_4` (`0x0000_0400`) no cambia.
- **Punto fijo de bootstrap de tres vías:** `Stage 0 → veloc1.wasm → veloc2.wasm → veloc3.wasm` y un `veloc` LLVM Nativo convergen en un módulo idéntico bit a bit de `965,730 B` (`veloc2.wasm == veloc3.wasm ==` salida de `veloc_native`), lo que demuestra que los backends WASM y LLVM Nativo ejecutan `veloc` de forma determinista.
- **Benchmark 6** en [`benchmarks/run_benchmarks.py`](benchmarks/run_benchmarks.py): compilar `veloc/src/main.velo` toma `303.79 ms` con Stage 0 (Rust), `360.17 ms` con `veloc` nativo (`1.19x`) y `871.27 ms` con `veloc` en Wasmtime (`2.87x`); el runner aborta si se rompe el punto fijo. Benchmarks 1–5 re-medidos con `velo 0.7.0` en [`benchmarks/RESULTS.es.md`](benchmarks/RESULTS.es.md).
- Nueva suite de aceptación [`tests/integration/veloc_v0_7_release_acceptance.rs`](tests/integration/veloc_v0_7_release_acceptance.rs) (`AT-41a..d`): metadatos de lanzamiento, punto fijo de tres vías, `velo fmt --check` + `veloc check` con 0 errores sobre los 16 módulos `veloc/src/*.velo`, y coherencia de documentación bilingüe y registro. Las pruebas de lanzamientos anteriores ahora leen la versión de `CARGO_PKG_VERSION`.


### M33 — Compilador *Self-Hosting* `veloc` Etapa 3 (Parte 2: `extern "C"` FFI, Concurrencia Estructurada `TaskGroup<T>` y Paridad Completa) (`VELO-SPEC-036`)
- Completó el compilador *self-hosting* de 16 módulos en 100% VELO puro [`veloc/`](veloc/velo.toml) añadiendo [`veloc/src/codegen_rt_task.velo`](veloc/src/codegen_rt_task.velo) y eliminando la última frontera `E0701`:
  - **`extern "C"` FFI (`VELO-SPEC-014`, `VELO-SPEC-019`):** importaciones `extern "C" { ... }` en el namespace WASM `"env"` y exportaciones sin *mangling* `pub extern "C" fn ...`, con validación estática de ABI (`E0601`), verificación de tipos FFI (`E0602` para escalares Nivel 1 y structs Nivel 2 `Decimal`/`#[repr(C)]`), y control *Default Deny* `effects [ffi.unsafe]` bajo `--profile systems` (`E0501`/`E0502`).
  - **Concurrencia Estructurada (`VELO-SPEC-018`):** planificador cooperativo determinista en [`veloc/src/codegen_rt_task.velo`](veloc/src/codegen_rt_task.velo) con `TaskGroup<T>` (`::new()`, `::collect_all()`, `.spawn()`, `.spawn_with_cleanup()`, `.cancel()`, `.len()`, `.run()`), `CancelToken` (`.is_cancelled()`, `.check()`), `TaskReport<T>` (`.is_ok()`, `.is_err()`, `.results()`, `.primary_error()`, `.secondary_errors()`, `.completed_count()`, `.cancelled_count()`, `.cleanup_count()`, `.policy_name()`), `Error::{task_cancelled, task_failed, code}` + `==`/`!=`, y `effects [concurrency.task]` (`E0501`).
  - **Carga de Módulos `std::*` en VELO Puro:** resolución automática de módulos puros (`std::text`, `std::math`, `std::finance`, `std::hash`, `std::sha3`, `std::testing`) en [`veloc/src/main.velo`](veloc/src/main.velo).
- Verificado mediante **`AT-40a..d`**: pasan las pruebas unitarias en VELO puro, `veloc` compila y ejecuta [`examples/structured_concurrency.velo`](examples/structured_concurrency.velo) con paridad bit-a-bit de `stdout` frente a Stage 0 `velo run`, compila [`examples/interop/c_calls.velo`](examples/interop/c_calls.velo) (`--profile systems`) y [`examples/interop/level2_exports.velo`](examples/interop/level2_exports.velo), valida negativos `E0601`/`E0602`/`E0501`/`E0502` y converge bit-a-bit en punto fijo (**`veloc2.wasm == veloc3.wasm`**).

### M32 — Compilador *Self-Hosting* `veloc` Etapa 3 (Parte 1: Generics & Traits Monomorfizados, Closures & Combinadores, `Box<T>` y Perfil `VELO SYSTEMS`) (`VELO-SPEC-035`)
- Evolucionó el compilador *self-hosting* en 100% VELO puro [`veloc/`](veloc/velo.toml) a través de sus **15** módulos (`span`, `diag`, `token`, `lexer`, `ast`, `parser`, `generics`, `checker`, `ir`, `wasm_bin`, `codegen_rt_col`, `codegen_rt_wasi`, `codegen_rt_sys`, `codegen_wasm`, `main`), eliminando las fronteras `E0701` de Etapa 2 para abstracciones núcleo y programación de sistemas (dejando únicamente `extern "C"` y `TaskGroup` para la Parte 2):
  - [`veloc/src/generics.velo`](veloc/src/generics.velo), [`veloc/src/parser.velo`](veloc/src/parser.velo), [`veloc/src/checker.velo`](veloc/src/checker.velo) y [`veloc/src/ir.velo`](veloc/src/ir.velo): generics monomorfizados completos (`struct`, `enum`, `fn`, `impl`), `trait`, `impl Trait for Type` (incluyendo tipos núcleo como `Decimal` e `impl<T: Bound> Trait for Wrapper<T>` condicionales), *turbofish* `::<T>` explícito (incluyendo patrones `match` y rutas) e inferencia por argumentos (`E0202`/`E0203`/`E0320`–`E0325`).
  - [`veloc/src/wasm_bin.velo`](veloc/src/wasm_bin.velo) y [`veloc/src/codegen_wasm.velo`](veloc/src/codegen_wasm.velo): funciones de primera clase `fn(P...) -> R`, *closures* capturantes (`|x| ...`, `|| ...`) compilados a `call_indirect` con secciones WASM 4 (`Table`) y 9 (`Element`) bajo seguridad `E0312`/`E0501`, trampolines para funciones nombradas y combinadores `.filter`/`.map`/`.fold` con inferencia automática de parámetros y retorno.
  - Heap controlado [`Box<T>`](examples/box_slices_and_hashset.velo) con soporte de ADTs recursivos (`enum Expr`, `Option<Box<Node>>`), `.as_ref()`/`.as_mut()`/`.into_inner()`/`.set()`/`*b`/`.as_ptr()`/`.as_mut_ptr()`, además de normalización canónica de ceros finales en `HashSet<Decimal>` / `HashMap<Decimal, V>` en [`veloc/src/codegen_rt_col.velo`](veloc/src/codegen_rt_col.velo).
  - [`VELO SYSTEMS`](examples/systems_arena_and_crypto.velo) (`--profile <easy|pro|systems>` en `check`/`emit-ir`/`build`), bloques `unsafe { ... }` (`E0502`/`E0503`), punteros crudos `*const T`/`*mut T` (`Ptr::null`, `.offset`, `.add`, `.read`, `.write` con `E0401`), allocator determinista `Arena` y primitivas `zeroize`/`ct_eq`/`ct_select_{u8,i16,u32}` sin ramas en [`veloc/src/codegen_rt_sys.velo`](veloc/src/codegen_rt_sys.velo), además de `std::crypto::random_bytes` sobre WASI `random_get` bajo `--allow-random` en [`veloc/src/codegen_rt_wasi.velo`](veloc/src/codegen_rt_wasi.velo).
- Verificado en WASM/WASI y LLVM Nativo mediante **`AT-39a..d`**: pasan las pruebas unitarias en VELO puro, `veloc` compila y ejecuta los **4** ejemplos insignia de Etapa 3 (`generics_and_traits`, `closures_and_slices`, `box_slices_and_hashset`, `systems_arena_and_crypto`) con paridad bit-a-bit de `stdout` frente a Stage 0 `velo run`, `random_bytes` aplica *Default Deny* vs `--allow-random`, pasan los negativos `E0202`/`E0203`/`E0312`/`E0320`–`E0324`/`E0401`/`E0501`–`E0503` + frontera restante `E0701` (`extern "C"`), y el bootstrap de punto fijo converge bit-a-bit (**`veloc2.wasm == veloc3.wasm`**).

### M31 — Compilador *Self-Hosting* `veloc` Etapa 2 (Parte 2: Tipos Compuestos, Colecciones, Enteros Fijos, WASI Modular, Carga Multi-Módulo, `std::hash` y Bootstrap *Fixed-Point*) (`VELO-SPEC-034`)
- Se completó la **Etapa 2 Parte 2** del compilador *self-hosting* en 100% VELO puro [`veloc/`](veloc/velo.toml) a través de sus **13** módulos (`ast`, `parser`, `checker`, `ir`, `wasm_bin`, `codegen_rt_col`, `codegen_rt_wasi`, `codegen_wasm`, `main`), alcanzando **autocompilación de punto fijo bit-a-bit idéntica (`veloc2.wasm == veloc3.wasm`)** ejecutándose directamente en Wasmtime:
  - [`veloc/src/ast.velo`](veloc/src/ast.velo) y [`veloc/src/parser.velo`](veloc/src/parser.velo): metadatos estructurados de patrones `match` (`arm_pat_slots`, `arm_pat_tags`) y preservación nominal de campos en `EXPR_STRUCT_LIT`.
  - [`veloc/src/checker.velo`](veloc/src/checker.velo) y [`veloc/src/ir.velo`](veloc/src/ir.velo): soporte completo de enteros de ancho fijo (`Int8..UInt64`, aritmética verificada contra overflow, `.wrapping_add/sub/mul`, `.rotate_left/right`, `from_*`/`try_from_*`/`wrapping_to_*`, `Int64::parse`, `Decimal::parse`), layouts uniformes para `struct`/`impl` (`&self`/`&mut self`), tuplas, `enum`s con `match` exhaustivo, `Option<T>`, `Vec<T>`, `Bytes`, `&[T]`/`&mut [T]`, bucles `for`, métodos de `String` + UTF-8, tablas `HashMap<K, V>` y `HashSet<T>` FNV-1a con orden de inserción, lowering multi-módulo transitivo (`lower_and_verify_ir_with_deps`) y compilación de `std::hash` (`standard_library/core/hash.velo`) en VELO puro; la frontera explícita `E0701` permanece para *closures*, `trait`, `extern "C"` y `unsafe`.
  - [`veloc/src/codegen_rt_col.velo`](veloc/src/codegen_rt_col.velo), [`veloc/src/codegen_rt_wasi.velo`](veloc/src/codegen_rt_wasi.velo), [`veloc/src/wasm_bin.velo`](veloc/src/wasm_bin.velo), [`veloc/src/codegen_wasm.velo`](veloc/src/codegen_wasm.velo) y [`veloc/src/main.velo`](veloc/src/main.velo): dimensionamiento dinámico de memoria WASM (`heap_start = align16(pool.next_offset)`), imports WASI Preview 1 modulares bajo demanda (`fd_read`, `path_open`, `args_get`, `environ_get`) con `__VELO_SANDBOX` *Default Deny* y protección anti-`..` equivalente a Stage 0, y resolución de `std::hash` vía `VELO_STDLIB_DIR` y directorios ancestro.
- Verificado en WASM/WASI y LLVM Nativo mediante **`AT-38a..d`**: los **13/13** módulos `veloc/src/*.velo` pasan `velo fmt --check` y `veloc check`, programas compuestos con WASI y `std::hash` igualan exactamente a Stage 0 `velo run` importando únicamente las primitivas WASI utilizadas, el overflow entero atrapa en runtime y **`veloc` compila `veloc/src/main.velo` → `veloc2.wasm`, que bajo Wasmtime compila `veloc3.wasm` con SHA-256 idéntico** (`AT-38c`).

### M30 — Compilador *Self-Hosting* `veloc` Etapa 2 (Parte 1: `VELO IR` Tipada, `verify_ir`, Emisor Binario WebAssembly 1.0 y `veloc build` Autónomo en VELO Puro) (`VELO-SPEC-033`)
- Evolucionó [`veloc/`](veloc/velo.toml) desde un frontend/verificador de Etapa 1 hacia un **compilador real generador de código en 100% VELO puro** que produce ejecutables `.wasm` independientes listos para Wasmtime sin invocar al compilador Stage 0 en Rust:
  - [`veloc/src/ir.velo`](veloc/src/ir.velo): `IrModule` SSA/CFG tipado (`Unit`, `Bool`, `Int64`, `UInt64`, `UInt32`, `Decimal` exacto de 128 bits, `String`, `Result<T, E>`, `Money`, `RoundingMode`, `DecimalError`, `Error`), parser entero base-10 `parse_decimal_128` (cero `Float64`), lowering determinista izquierda-a-derecha con desplazamientos `UInt32` y diagnóstico explícito `E0701` en la frontera M31, además del verificador obligatorio `verify_ir` (`E0901`).
  - [`veloc/src/wasm_bin.velo`](veloc/src/wasm_bin.velo): codificador binario WebAssembly 1.0 cero-dependencias (`ByteWriter`, LEB128/SLEB128, `WasmFuncBody`, `WasmModuleBuilder`, secciones 1, 2, 3, 5, 6, 7, 10 y 11).
  - [`veloc/src/codegen_wasm.velo`](veloc/src/codegen_wasm.velo): compilador VELO IR → WASI Preview 1 (`compile_ir_to_wasm`) con máquina de estados CFG multi-bloque `br_table`, memoria lineal/strings y runtime entero exacto (`i32`/`i64`, cero `f32`/`f64`) `BigU512` + `Decimal128` con los 6 modos de redondeo (`HALF_UP`, `HALF_EVEN`, `DOWN`, `UP`, `FLOOR`, `CEILING`).
  - Ampliaciones en [`veloc/src/parser.velo`](veloc/src/parser.velo) (saltos de línea en `parse_if_expr` y preservación de base `radix` en `EXPR_INT`), [`veloc/src/checker.velo`](veloc/src/checker.velo) (`sub_str`, normalización `&Bytes`, helpers explícitos de conversión entera y `EXPR_TUPLE_INDEX`) y [`veloc/src/main.velo`](veloc/src/main.velo) (`veloc emit-ir` y `veloc build <archivo.velo> [-o <salida.wasm>]` + `self-check` ampliado).
- Verificado en WASM/WASI y LLVM Nativo mediante **`AT-37a..d`**: pasan las pruebas unitarias en `ir.velo`, `wasm_bin.velo` y `main.velo`, los **11/11** módulos `veloc/src/*.velo` pasan `veloc check` con 0 errores, `veloc build` emite binarios `.wasm` **bit-a-bit idénticos** desde WASM y Nativo ejecutándose directamente en Wasmtime con salida `stdout` exacta respecto a Stage 0 `velo run`, cero tipos flotantes en `.wasm` generado, bloqueo *Default Deny* ante falta de `--allow-fs` y aborto limpio ante `E0305`/`E0306`/`E0401`/`E0701` sin escribir archivos `.wasm`.

---

## `v0.6.0` (Verificado — Hitos M26–M29)

### M29 — Compilador *Self-Hosting* `veloc` Etapa 1 (Parte 2: Verificador Semántico, Decimal y de Efectos en VELO Puro) y Lanzamiento Oficial `VELO v0.6.0` (`VELO-SPEC-032`)
- Se completó la **Etapa 1 Parte 2** del compilador *self-hosted* [`veloc/`](veloc/velo.toml) escrito 100% en VELO puro:
  - Se amplió [`veloc/src/diag.velo`](veloc/src/diag.velo) con soporte de advertencias (`warning(...)`, `W0101`), `error_count` / `warning_count` y serialización determinista RFC 8259.
  - Se ampliaron [`veloc/src/ast.velo`](veloc/src/ast.velo) y [`veloc/src/parser.velo`](veloc/src/parser.velo) con almacenamiento completo en arena para sentencias, argumentos, campos, *closures* y vinculaciones de `match` (`block_stmts`, `arg_exprs`, `field_names`/`field_types`, `closure_param_*`, `arm_bind_*`, `EXPR_CAST`, `else_kind`, metadatos `impl`) sin duplicar pasadas.
  - Se creó [`veloc/src/checker.velo`](veloc/src/checker.velo) implementando resolución léxica (`E0201`), inferencia y verificación de tipos (`E0301`), prohibición de conversiones numéricas implícitas (`E0302`), aridad de llamadas (`E0303`), prohibición de `/` directo en decimales (`E0305`), separación de divisas `Money<C>` (`E0306`), inmutabilidad por defecto (`E0401`), efectos transitivos *Default Deny* (`E0501` incluyendo `unsafe`) y advertencias de `Result` sin usar (`W0101` + `--deny unused-result`).
  - Se añadió resolución transitiva de módulos locales (`load_local_dep_asts`) y el subcomando `veloc check [--deny unused-result] <archivo.velo>` en [`veloc/src/main.velo`](veloc/src/main.velo).
- Se elevó la versión del workspace y la CLI (`Cargo.toml`) a **`0.6.0`** preservando compatibilidad binaria aditiva **`VELO_ABI_V0_4` (`0x0000_0400`)** en los 25 crates del workspace (cero dependencias Rust externas).
- Se añadió el Benchmark 5 (`benchmarks/veloc_self_parse/bench_sample.velo` + `Benchmark 5a/5b` en `benchmarks/run_benchmarks.py`) midiendo `veloc` al verificar el fixture financiero (`8.80 ms` LLVM Nativo / `10.03 ms` WASM) y su propio módulo `checker.velo` de 2,054 líneas (`42.99 ms` WASM / `43.38 ms` LLVM Nativo, 7,295 expresiones AST), publicando los resultados reproducibles `v0.6.0` en `benchmarks/RESULTS.md` y `benchmarks/RESULTS.es.md`.
- Verificado extremo a extremo en WASM/WASI y LLVM Nativo mediante **`AT-36a..d`**: los **8** módulos de `veloc/src/*.velo` y los ejemplos insignia pasan `veloc check` con 0 errores y JSON bit-a-bit idéntico, todos los diagnósticos negativos `E0201..W0101` y `--deny unused-result` coinciden exactamente, `velo 0.6.0` CLI / `fmt --check` / `test` / `doc` pasan y la documentación bilingüe (`EN` + `ES`) queda sincronizada.

### M28 — Compilador *Self-Hosting* `veloc` Etapa 1 (Parte 1: Lexer, Parser, AST y Diagnósticos JSON en 100% VELO Puro) (`VELO-SPEC-031`)
- Se creó el paquete real del compilador *self-hosted* **`veloc/`** en 100% VELO puro (`veloc/velo.toml` + `veloc/src/{span,diag,token,lexer,ast,parser,main}.velo`, cero código Rust dentro de `veloc/`):
  - Lexer completo `VELO-SPEC-001` (`lexer.velo` + `token.velo` + `span.velo`) preservando literales decimales base-10 exactos verbatim sin `Float64`, con soporte para `0x`/`0b`/`0o`, sufijos `i8..u64`/`f32`/`f64`, escapes UTF-8, comentarios `/* */` anidados, índice línea/columna `LineIndex` 1-based y diagnósticos `E0001..E0005`.
  - AST tipado indexado en arena (`ast.velo`) y parser Pratt + descenso recursivo completo (`parser.velo`) cubriendo toda la gramática VELO v0.5/v0.6 (`import`, `fn`, `struct`, `enum`, `trait`, `impl`, `const`, `type`, `extern "C"`, `#[repr(C)]`, genéricos anidados `>>`, *struct shorthand*, `.0.1`, `match`, *closures*, `unsafe`, `effects [...]`) con recuperación multi-error `E0101..E0103` y CLI JSON RFC 8259 (`self-check`, `lex`, `parse [--ast]`).
- Se corrigió el lowering real de `Item::Const` / `pub const` en `compiler/ir/src/lib.rs`, detectado durante el *dogfooding* de *self-hosting*, soportando constantes de todos los tipos núcleo (`Int8..UInt64`, `Decimal`, `Bool`, `String` y expresiones constantes).
- Verificado en `AT-35a..d` en **WASM/WASI y LLVM Nativo**: `veloc` autoparsea sus **7** archivos fuente propios (`veloc/src/*.velo`) y **10** archivos complejos del repositorio (incluyendo `pqc_financial_vault.velo`, `pqc_dsa.velo` y `std::testing`) con 0 errores y JSON bit-a-bit idéntico, pasa `velo fmt --check` / `velo doc` / `velo test` y reporta diagnósticos negativos exactos + rechazo *Default Deny* (**158/158** pruebas del workspace en verde, 0 advertencias de Clippy).

### M27 — `velo test` v2: Property-Based Testing en VELO Puro (`std::testing`) y Efectos Mockeables Deterministas (`VELO-SPEC-030`)
- Se añadió el módulo en VELO puro **`std::testing`** (`standard_library/core/testing.velo`, 14.º módulo `std::*`, integrado en el autocompletado de `velo lsp`) con PRNG determinista SplitMix64 **`Rng`**, generadores con sesgo a valores frontera (`Int64`, `Decimal` financiero exacto sin `Float64`, `Bytes`, `String` ASCII) y **shrinking automático** hasta el contraejemplo mínimo (`check_i64`, `check_i64_pair`, `check_decimal`, `check_bytes`), junto a `test_seed` y reportes estructurados en `stderr` (`assert_*_prop`).
- Se amplió **`velo test`** (`compiler/driver`, `compiler/cli`, `compiler/codegen`, `runtime/ffi`) con `--seed <u64>`, `--filter <substr>`, sandbox de sistema de archivos efímero aislado por caso de prueba (`--mock-fs`, `--mock-fs-file <rel=data>` con validación anti-escape y limpieza automática), CSPRNG determinista SplitMix64 exclusivo de pruebas (`--mock-random`, idéntico bit-a-bit entre WASM/WASI, LLVM Nativo y `std::testing::Rng::new`), `--mock-all`, sugerencia de reproducción ante fallo (`reproduce with: velo test --seed <N>`) y rechazo estricto de `--mock-*`/`--seed` en `velo run`.
- Se cerró la paridad *Default Deny* en `velo test --target native` (enrutando pruebas nativas mediante `run_native_with_caps` con `__VELO_SANDBOX=1`) y se corrigió la emisión de la tabla `funcref` WASM (Sección 4 en `wasm_bin.rs`/`codegen`) cuando existe `call_indirect` en módulos con cero *closures* instanciados.
- Se añadió [`examples/property_testing_financial.velo`](examples/property_testing_financial.velo) y se verificó extremo a extremo en WASM/WASI y LLVM Nativo en `AT-34a..d` (**154/154** pruebas del workspace en verde, 0 advertencias de Clippy).

### M26 — Política Formal de Seguridad (`SECURITY.md`) y Servidor Oficial `velo lsp` Cero Dependencias (`VELO-SPEC-029`)
- Se añadieron políticas de seguridad bilingües en la raíz ([`SECURITY.md`](SECURITY.md) y [`SECURITY.es.md`](SECURITY.es.md)) declarando transparentemente garantías verificadas, límites actuales (auditoría FIPS 140-3, fronteras `unsafe`/`ffi.unsafe`, hashing determinista FNV-1a) y reporte privado de vulnerabilidades.
- Se expuso `velo_driver::AnalysisSnapshot` y `analyze_source_with_path` en `compiler/driver/src/lib.rs` reutilizando el pipeline estático real del compilador sin ejecutar código de usuario ni duplicar fases.
- Se implementó el servidor oficial **LSP 3.17** **`velo lsp`** (`compiler/cli/src/json.rs` + `compiler/cli/src/lsp.rs`) con cero crates Rust externos y `#![forbid(unsafe_code)]`: JSON-RPC 2.0 `Content-Length` sobre `stdio`, `textDocument/publishDiagnostics` en vivo, `textDocument/hover` con tipos inferidos, `effects` y comentarios `///`, `textDocument/definition`, `textDocument/completion` contextual (`RoundingMode::*`, `std::*`, `std::crypto::*`, `.`, símbolos locales, tipos y palabras clave), `textDocument/formatting` canónico (`velo-fmt`) y `textDocument/documentSymbol` jerárquico.
- Se añadieron guías bilingües para Neovim, Helix, Zed y VS Code ([`editors/README.md`](editors/README.md) y [`editors/README.es.md`](editors/README.es.md)) y se verificaron sesiones `velo lsp` reales en vivo en `AT-33a..d` + pruebas unitarias JSON de `velo-cli` (**150/150** pruebas del workspace en verde, 0 advertencias de Clippy).

---

## `v0.5.0` (Verificado — Hitos M22–M25)

### M25 — Bóveda Financiera Poscuántica, Interop en Vivo OpenSSL 3.6.2, Benchmarks PQC y Lanzamiento `v0.5.0` (`VELO-SPEC-028`)
- Se añadió el ejemplo insignia extremo a extremo de Bóveda Financiera Poscuántica en VELO puro ([`examples/pqc_financial_vault.velo`](examples/pqc_financial_vault.velo)) integrando `Decimal` / `Money<USD>` exacto de 128 bits (`HALF_EVEN`), firma `ML-DSA-65` (`ctx = "velo-vault-v1"`), sellado `VPQ\x01` (`ML-KEM-768` + `ChaCha20-Poly1305`), persistencia en disco *Default Deny* (`std::fs` + `--allow-fs`), verificación `SHA3-256` y borrado volátil `zeroize`.
- Se elevó la versión del workspace y la CLI a **`0.5.0`** preservando compatibilidad binaria aditiva **`VELO_ABI_V0_4` (`0x0000_0400`)** en los 25 crates del workspace (cero crates Rust externos).
- Se añadió el Benchmark 4 reproducible (`benchmarks/pqc_suite/bench.velo`: suite poscuántica completa en VELO puro `ML-KEM-768` + `ChaCha20-Poly1305` 1 KB + `ML-DSA-65` ejecutándose en **`14.15 ms`** en LLVM Nativo / **`29.48 ms`** en WASM/WASI en un `.wasm` standalone de ~158 KB) y se publicaron benchmarks `v0.5.0` en `benchmarks/RESULTS.md` y `benchmarks/RESULTS.es.md`.
- Verificado con `AT-32a..c` incluyendo **interoperabilidad en vivo VELO ↔ OpenSSL 3.6.2** (`openssl pkeyutl -decap` sobre ciphertext `ML-KEM-768` aleatorio de VELO + `openssl pkeyutl -verify` sobre firma `ML-DSA-65` *hedged* de VELO en WASM y LLVM Nativo), `velo --version`/`doctor` `0.5.0`, `velo fmt --check` y `velo doc` sobre los **13** módulos de `standard_library/core` (**145/145** pruebas del workspace en verde, 0 advertencias de Clippy).

### M24 — Firmas Digitales Poscuánticas en VELO Puro: `std::crypto::pqc_dsa` `ML-DSA-65` (NIST FIPS 204) (`VELO-SPEC-027`)
- Se añadió el módulo en VELO puro **`std::crypto::pqc_dsa`** (`standard_library/core/pqc_dsa.velo`) implementando **NIST FIPS 204 `ML-DSA-65`** (Categoría NIST 3 / Dilithium3: $q = 8380417$, $(k,\ell) = (6,5)$, $\eta = 4$, $\tau = 49$, $\gamma_1 = 2^{19}$, $\gamma_2 = 261888$, $\omega = 55$; `pk` 1,952 B, `sk` 4,032 B, `signature` 3,309 B) con reducción Montgomery y NTT/InvNTT sin divisiones ni ramas (`ZETAS_MONT[256]`), `Decompose` verificado exhaustivamente, empaquetado canónico de hints, separación de dominio por contexto (`M' = 0x00 || len(ctx) || ctx || M`, rechazando `ctx > 255` con `InvalidFormat = 5`), struct Move `MlDsa65KeyPair` (`E0402`), `ct_eq` en tiempo constante y `zeroize` volátil sobre semillas/claves secretas.
- Se proveyó firma determinista auditable (`ml_dsa_65_keygen_derand`, `ml_dsa_65_sign_derand`, `ml_dsa_65_sign_deterministic`, `ml_dsa_65_verify`) y firma protegida *hedged* con CSPRNG (`ml_dsa_65_keygen`, `ml_dsa_65_sign`) bajo `effects [crypto.random]` y `--allow-random`.
- Se registró `std::crypto::pqc_dsa` en `compiler/driver/src/modules.rs`, se añadió [`examples/pqc_ml_dsa_65.velo`](examples/pqc_ml_dsa_65.velo) (integrado en `backend_parity.rs`) y se verificó paridad bit-a-bit contra **OpenSSL 3.6.2 / NIST FIPS 204 `ML-DSA-65`** en WASM/WASI y LLVM Nativo (`O0`/`O1`) en `AT-31a..d` (**142/142** pruebas del workspace en verde, 0 advertencias de Clippy).

### M23 — Cifrado Autenticado en VELO Puro (`std::crypto::aead` RFC 8439) y Sobres Sellados Poscuánticos (`VPQ\x01`) (`VELO-SPEC-026`)
- Se añadió el módulo en VELO puro **`std::crypto::aead`** (`standard_library/core/aead.velo`) implementando **RFC 8439 `AEAD_CHACHA20_POLY1305`**: ChaCha20 ARX sobre `UInt32` (cero tablas S-box, control de envoltura de contador), Poly1305 exacto en 5 extremidades de 26 bits sobre $2^{130}-5$ con reducción modular final sin ramas (`ct_select_u32`), verificación de etiqueta en tiempo constante (`ct_eq`) antes de exponer texto plano, struct Move `AeadSealed` (`E0402`), borrado volátil `zeroize` sobre claves de un solo uso y keystreams, y APIs separada (`chacha20_poly1305_encrypt`/`decrypt`) y combinada (`chacha20_poly1305_seal`/`open`).
- Se amplió **`std::crypto::pqc`** (`standard_library/core/pqc.velo`) con Sobres Sellados Poscuánticos versionados **`VPQ\x01`** (`pqc_seal_derand`, `pqc_seal` bajo `effects [crypto.random]` y `pqc_open`): deriva `(aead_key, aead_nonce)` mediante `SHAKE256("VELO-PQC-SEAL-V1" || ct_kem || ss, 44)`, vincula criptográficamente `"VPQ\x01" || ct_kem || aad` en la etiqueta Poly1305 y rechaza cualquier alteración de 1 bit en las 5 zonas (cabecera, ciphertext KEM, payload, etiqueta o AAD) con `InvalidFormat (5)` limpiando todos los secretos intermedios con `zeroize`.
- Se registró `std::crypto::aead` en `compiler/driver/src/modules.rs`, se añadió [`examples/pqc_sealed_envelope.velo`](examples/pqc_sealed_envelope.velo) (integrado en `backend_parity.rs`) y se verificó paridad bit-a-bit contra RFC 8439 §2.4.2, §2.5.2 y §2.8.2 más OpenSSL 3.6.2 ML-KEM-768 en WASM/WASI y LLVM Nativo (`O0`/`O1`) en `AT-30a..d` (**138/138** pruebas del workspace en verde, 0 advertencias de Clippy).

### M22 — Núcleo Poscuántico en VELO Puro: `std::sha3` (NIST FIPS 202) y `std::crypto::pqc` `ML-KEM-768` (NIST FIPS 203) (`VELO-SPEC-025`)
- Se añadió el módulo en VELO puro **`std::sha3`** (`standard_library/core/sha3.velo`) implementando NIST **FIPS 202** `Keccak-f[1600]` sobre 25 carriles `UInt64` con `.rotate_left`, exponiendo `sha3_256`, `sha3_512`, `sha3_256_hex`, `sha3_512_hex`, `shake128` y `shake256` (validando `out_len >= 0` → `InvalidFormat = 5`).
- Se añadió el módulo en VELO puro **`std::crypto::pqc`** (`standard_library/core/pqc.velo`) implementando NIST **FIPS 203 `ML-KEM-768`** ($n = 256, q = 3329, k = 3, \eta_1 = \eta_2 = 2, d_u = 10, d_v = 4$; `ek` 1,184 B, `dk` 2,400 B, `ciphertext` 1,088 B, `shared_secret` 32 B) con structs no-`Copy` de semántica Move (`MlKem768KeyPair`, `MlKem768Encap`), reducción Barrett y `Compress_{1,4,10}` sin ramas ni divisiones, NTT/InvNTT *in-place* sobre `&mut [Int16]`, validaciones FIPS 203 §7.2 (`< 3329`) y §7.3 (`ct_eq` del hash incrustado), rechazo implícito en tiempo constante (`ct_eq` + `ct_select_u8`), borrado volátil `zeroize` sobre secretos intermedios, API determinista auditable (`ml_kem_768_keygen_derand`, `ml_kem_768_encaps_derand`, `ml_kem_768_decaps`) y API con CSPRNG del SO/WASI (`ml_kem_768_keygen`, `ml_kem_768_encaps`) bajo `effects [crypto.random]` y `--allow-random`.
- Se registraron `std::sha3` y `std::crypto::pqc` en `compiler/driver/src/modules.rs`, se añadió [`examples/pqc_ml_kem_768.velo`](examples/pqc_ml_kem_768.velo) (integrado en `backend_parity.rs`) y se verificó paridad bit-a-bit contra los 12 vectores oficiales NIST FIPS 202 y el vector oficial **OpenSSL 3.6.2 / NIST FIPS 203 `ML-KEM-768`** en WASM/WASI y LLVM Nativo (`O0`/`O1`) en `AT-29a..d` (**134/134** pruebas del workspace en verde, 0 advertencias de Clippy).

---

## `v0.4.0` (Verificado — Hitos M17–M21)

### M21 — Prueba de *Self-Hosting Readiness*, Benchmarks `v0.4.0` y Cierre `v0.4.0` (`VELO-SPEC-024`)
- Se construyó un mini-compilador e intérprete de expresiones decimales exactas completo en VELO puro (`examples/self_host_mini_compiler.velo`) integrando todas las capacidades de `v0.4.0`: lectura desde disco vía `std::fs::read_to_string` con `--allow-fs` (y respaldo Default Deny), huella SHA-256 con `std::hash::sha256_hex`, lexer orientado a datos sobre `Bytes` UTF-8, `impl Parser` recursivo construyendo ASTs `Box<Expr>`, resolución de símbolos con `HashSet`/`HashMap`, evaluación decimal exacta de 128 bits y `Arena::reset_zeroize()` + `std::crypto::ct_eq`.
- Se elevó la versión del workspace y la CLI a **`0.4.0`** (`VELO_ABI_V0_4` `0x0000_0400`), se actualizó `benchmarks/run_benchmarks.py` y se publicaron benchmarks reproducibles `v0.4.0` (`benchmarks/RESULTS.md` y `benchmarks/RESULTS.es.md`: #1 absoluto `6.14 ms` nativo en `/ 3 HALF_EVEN`, `7.62 ms` nativo en contabilidad decimal y `82.73 ms` nativo en bucle `Int64` al nivel de C/Rust).
- Verificado con `AT-28a..c` (paridad WASM vs LLVM Nativo `O0`/`O1`, diagnósticos de error en VELO puro, `velo --version`/`doctor` `0.4.0`, `velo fmt --check` y `velo doc` cubriendo los 9 módulos de `standard_library/core`) y documentación bilingüe `EN` + `ES` sincronizada (**130/130** pruebas del workspace en verde, 0 advertencias de Clippy).

### M20 — Perfil `VELO SYSTEMS` (`unsafe`, `*const T`/`*mut T`, `Arena`) y Primitivas Criptográficas (`zeroize`, `ct_*`) (`VELO-SPEC-023`)
- Se añadieron bloques explícitos `unsafe { ... }` (sentencia y expresión con valor) en AST, parser, enlazador de módulos, monomorfizador, resolver, semántica, VELO IR (`InstKind::UnsafeEffectBarrier`) y `compiler/effects`, exigiendo `effects [sys.unsafe]` (`E0501`) y `--profile systems` (`E0502`).
- Se añadieron punteros crudos `*const T` y `*mut T` (`TypeExprKind::RawPtr`, `Type::RawPtr`, `IrType::RawPtr`, soporte en `velo doc` y `velo fmt`), creación segura (`Ptr::null::<T>()`, `Ptr::null_mut::<T>()`, `.as_ptr()`, `.as_mut_ptr()`, `.is_null()`, `.as_const()`) y operaciones exclusivas de `unsafe` (`.read()`, `.write()`, `.offset()`, `.add()`, `.sub()` emitiendo `E0503` fuera de `unsafe`, `E0401` en escritura sobre `*const T` y `E0312` sobre `*const &T`).
- Se implementó el allocator determinista **`Arena`** (`Arena::new`, `.capacity()`, `.used()`, `.remaining()`, `.alloc_bytes(size, align) -> Result<&mut [UInt8], Error>`, `.alloc_raw(size, align)`, `.reset()` O(1) y `.reset_zeroize()`) con códigos `AbiStatus::OutOfMemory (15)` / `InvalidFormat (5)` y procedencia CFG/NLL (`E0403` ante reset con slice activo, `E0404` ante retorno colgante, `E0402` tras Move); se refinó además la propagación de `ResultUnwrapErr`/`MakeErr` en `compiler/ownership` para que `?` sobre `Result<&mut [UInt8], Error>` no genere falsos `E0404`.
- Se amplió `std::crypto` (`standard_library/core/crypto.velo`) con `zeroize(&mut [UInt8])` volátil (`write_volatile` + `compiler_fence(SeqCst)` en `runtime/ffi`, inmune a eliminación por LLVM `-O2`), `ct_eq(&[UInt8], &[UInt8])` en tiempo constante y `ct_select_u8` / `ct_select_i16` / `ct_select_u32` sin ramas (base directa para `std::crypto::pqc`), respaldados por `compiler/codegen/src/wasm_m20_runtime.rs` (cero importaciones WASI extra) y `VELO_ABI_V0_4` en `runtime/ffi`.
- Verificado con `AT-27a..d`, `examples/systems_arena_and_crypto.velo`, `velo fmt --check` y paridad bit-a-bit WASM vs LLVM Nativo en `O0` y `O1` (**127/127** pruebas del workspace en verde, 0 advertencias de Clippy).

### M19 — E/S Real OS/WASI (`std::fs`, `std::io`, `std::env`, `std::process`) y CSPRNG (`std::crypto`) bajo *Default Deny* (`VELO-SPEC-022`)
- Se añadieron cinco módulos de biblioteca estándar embebidos en el compilador (`standard_library/core/{fs,io,env,process,crypto}.velo`): `std::fs` (`read_bytes`, `read_to_string`, `write_bytes`, `write_string`, `exists`), `std::io` (`eprint`, `read_line`), `std::env` (`args`, `var`), `std::process` (`exit`) y `std::crypto` (`random_bytes`, base CSPRNG para la capa poscuántica `std::crypto::pqc`).
- Se impusieron efectos *Default Deny* en compilación en `compiler/effects` (`fs.read`, `fs.write`, `io.stderr`, `io.stdin`, `env.read`, `process.exit`, `crypto.random` → `E0501`, subsumibles por efectos padre `fs`/`io`/`env`/`process`/`crypto`) y `W0101` al ignorar `Result`.
- Se implementó lowering modular WASI Preview 1 (`compiler/codegen/src/wasm_m19_runtime.rs`) emitiendo importaciones WASI adicionales (`fd_read`, `fd_close`, `fd_prestat_*`, `path_open`, `args_*`, `environ_*`, `random_get`) SOLO cuando el módulo las usa, preservando compatibilidad con entornos web/Node.js mínimos.
- Se implementaron las funciones nativas `VELO_ABI_V0_4` (`runtime/ffi`) con cero crates de terceros, sandbox canónico anti-*path-traversal* para archivos y CSPRNG nativo del SO (`arc4random_buf` en macOS/BSD, `/dev/urandom` en Linux/Unix).
- Se añadieron flags de capacidades *Default Deny* en `velo run` y `velo-driver` (`RunCapabilities`): `--allow-fs <dir>` (repetible), `--allow-env[=<KEY>]`, `--env <KEY=VAL>`, `--allow-random` y `-- <args...>`, denegando por defecto FS, entorno/argumentos y CSPRNG con `AbiStatus::PermissionDenied (14)` en ambos backends y ocultando variables internas `__VELO_*`.
- Verificado con `AT-26a..d`, `examples/os_io_and_csprng.velo`, `velo fmt --check` sobre los 5 nuevos módulos `std::*` y paridad bit-a-bit WASM vs LLVM Nativo en `stdout`, `stderr` y código de salida en `O0` y `O1` (**123/123** pruebas del workspace en verde, 0 advertencias de Clippy).

### M18 — Heap Controlado (`Box<T>`), ADTs Recursivos Seguros, Slices Mutables `&mut [T]` y `HashSet<T>` Determinista (`VELO-SPEC-021`)
- Se añadió asignación controlada en heap con propiedad única **`Box<T>`** (`Box::new`, `.as_ref()`, `.as_mut()`, `.set()`, `.into_inner()`, `*b` sobre tipos `Copy`) en tipos, resolver, monomorfizador, semántica, VELO IR + verificador, WASM (puntero de 4 bytes en memoria lineal) y LLVM Nativo (`ptr` de 8 bytes vía `velo_abi_v0_3_alloc`).
- Se habilitaron `enum` AST recursivos seguros (ej. `enum Expr { Lit(Decimal), Add(Box<Expr>, Box<Expr>) }`) y listas enlazadas `struct` (`Option<Box<Node>>`) manteniendo `E0311` sobre recursión inline directa y `E0312` sobre `Box<&T>`; se añadió soporte transparente de receptores `&T`/`&mut T` en IR para que `b.as_mut().method()` mute structs en heap in-place.
- Se añadieron slices mutables cero-copia verificados por límites **`&mut [T]`** (`TypeExprKind::MutSlice`, `v.as_mut_slice()`, `v.slice_mut(a, b)`, `ms[a..b]`, `ms[i] = val`, `ms.swap(i, j)`, `v.swap(i, j)`, `ms.as_slice()`, `for x in ms`, además de soporte en `velo fmt` y `velo doc`) con trap determinista `AbiStatus::IndexOutOfBounds (9)` y procedencia transitiva de préstamos CFG/NLL (`E0401`/`E0402`/`E0403`/`E0404`).
- Se añadió **`HashSet<T>`** determinista con orden de inserción preservado (`HashSet::<T>::new()`, `.insert() -> Bool`, `.contains() -> Bool`, `.remove() -> Bool`, `.len()`, `.is_empty()`, `.to_vec()`, `for item in &s` / `for item in s`) sobre `String`, los 8 anchos enteros, `Bool` y `Decimal` canónico (`1.0 == 1.00`), bajado limpiamente a `IrType::HashMap(T, Unit)` sin duplicar motores de hash (`E0313` en tipos inválidos como `Float64`).
- Verificado con `AT-25a..d`, `examples/box_slices_and_hashset.velo`, `velo fmt --check` y paridad bit-a-bit WASM vs LLVM Nativo en `O0` y `O1` (**119/119** pruebas del workspace en verde, 0 advertencias de Clippy).

### M17 — Enteros de Ancho Fijo (`Int8..UInt64`), Operadores Bit a Bit, `Bytes`/UTF-8 y `std::hash` en VELO Puro (`VELO-ADR-008`, `VELO-SPEC-020`)
- Se evolucionó aditivamente la ABI a **`VELO_ABI_V0_4` (`0x0000_0400`)** y `VELO IR v0.4.0`, conservando `AbiStatus 0..=12` y reservando `NotFound = 13`, `PermissionDenied = 14`, `OutOfMemory = 15`, `ProcessFailed = 16` e `InvalidUtf8 = 17`.
- Se añadieron los tokens bit a bit (`^`, `~`, `<<`, `>>`), precedencia Pratt con operadores de bits más fuertes que las comparaciones, división de `>>` en genéricos anidados (`Vec<Vec<UInt8>>`) y formateo canónico en `velo-fmt` para operadores bit a bit y `~`/`&`/`|`.
- Se implementaron de extremo a extremo los 8 tipos enteros de ancho fijo (`Int8..Int64`, `UInt8..UInt64`) en semántica, IR + verificador, optimizador exacto, WASM (cargas/almacenamientos de 1/2/4/8 bytes + SSA `i64` canónico + overflow verificado) y LLVM Nativo (`i8`/`i16`/`i32`/`i64` + `@llvm.{s,u}{add,sub,mul}.with.overflow`), incluyendo mínimos con signo (`-128i8`), `print` sin signo (`UInt64::MAX`) y claves `HashMap` de cualquier ancho entero.
- Se implementaron conversiones explícitas sin pérdida silenciosa (`Dst::from_<src>` sin pérdida, `Dst::try_from_<src> -> Result<Dst, Error>` verificada, `.wrapping_to_<dst>()` truncamiento modular explícito), además de `.wrapping_add/sub/mul` y `.rotate_left/right`.
- Se añadieron `Bytes` contiguo de 1 byte (`Vec<UInt8>`), `Bytes::new()`, `String::as_bytes()`, `String::byte_at()` en O(1), `String::from_utf8()` con validación estricta RFC 3629 (`AbiStatus::InvalidUtf8 = 17`) y el módulo en VELO puro `standard_library/core/hash.velo` (`std::hash`: SHA-256 FIPS 180-4 `sha256_bytes`, `sha256_hex`, `bytes_to_hex`).
- Verificado con `AT-24a..d`, `examples/bytes_and_sha256.velo`, vectores oficiales NIST SHA-256 y paridad bit-a-bit WASM vs LLVM Nativo en `O0` y `O1` (**115/115** pruebas del workspace en verde, 0 advertencias de Clippy).

---

## `v0.3.0` (Verificado — Hitos M12–M16)

### M16 — Interoperabilidad Nivel 2 (`VeloDecimal` 128-bit, `#[repr(C)]`), `velo doc` y Cierre `v0.3.0` (`VELO-SPEC-019`)
- Se añadieron `TokenKind::Hash` (`#`), parseo y formateo (`velo-fmt`) del atributo `#[repr(C)]` sobre structs y verificación estricta de frontera FFI Nivel 2 (`E0602` en parser, monomorfizador y post-pasada semántica) admitiendo `Decimal` de 128 bits (`VeloDecimal`) y structs planos `#[repr(C)]` no vacíos ni genéricos (incluyendo anidados) a través de `extern "C"`.
- Se implementó convención C-ABI Nivel 2 portable en LLVM Nativo (parámetros `const T*` y retorno final `T* out` para `VeloDecimal` y structs `#[repr(C)]`, manteniendo escalares Nivel 1 por valor directo) y se exportó `__velo_alloc` en módulos WebAssembly.
- Se actualizaron `--emit-c-header` (emitiendo `VeloDecimal` + `velo_dec_from_parts`, `typedef struct` ordenados topológicamente y firmas C99/C++11 exactas) y `--emit-web-bindings` (emitiendo interfaces TypeScript, códecs decimales de 128 bits con `BigInt` cero-`Float64` y marshaling tipado de structs vía `__velo_alloc`).
- Se implementó el subcomando generador de documentación **`velo doc [archivo.velo|directorio] [-o <salida.md>]`** (`compiler/cli/src/docgen.rs`) extrayendo comentarios `///`, `#[repr(C)]`, genéricos/*bounds*, variantes, `extern "C"`, métodos `impl` y `effects [...]`.
- Se elevó la versión del workspace y la CLI a **`0.3.0`**, se añadieron `examples/interop/level2_exports.velo`, `c_level2_helper.c` y `c_level2_calls.velo`, se publicaron benchmarks reproducibles `v0.3.0` (`benchmarks/RESULTS.md` y `RESULTS.es.md`) y se verificaron ejecuciones reales en C99 (`-std=c99 -Wall -Wextra -Werror`) y Node.js v24 en `AT-23a..d` (**111/111** pruebas del workspace en verde, 0 advertencias de Clippy).

### M15 — Concurrencia Estructurada (`TaskGroup<T>`, `CancelToken`, `TaskReport<T>`, `fail_fast`) (`VELO-SPEC-018`)
- Se creó el crate modular `#![no_std]` sin `unsafe` **`runtime/task`** (`velo-rt-task`) definiendo `TaskPolicy::{FailFast, CollectAll}`, `TaskState` y `TaskGroupState` (25 crates en el workspace, 0 dependencias de terceros).
- Se añadieron los tipos de concurrencia estructurada `CancelToken` (`is_cancelled()`, `check() -> Result<Unit, Error>`), `TaskGroup<T>` (`new()` con política `fail_fast` por defecto, `collect_all()`, `spawn`, `spawn_with_cleanup`, `cancel`, `len` y `run()` que consume Ownership) y `TaskReport<T>` (`is_ok`, `is_err`, `results`, `primary_error`, `secondary_errors`, `completed_count`, `cancelled_count`, `cleanup_count`, `policy_name`).
- Se añadieron constructores y comparación de códigos en `Error` (`Error::from_code(i64)`, `Error::task_cancelled()`, `Error::task_failed()`, `.code() -> Int64`, `==` / `!=`).
- Se integró el efecto *Default Deny* **`concurrency.task`** de forma directa y transitiva en `compiler/effects` (`E0501`, cubierto por `effects [concurrency]`), junto con mutabilidad (`E0401`), uso tras `.run()` (`E0402`), rechazo de `.run()` sobre referencias (`E0301`) y manejo obligatorio de `Result` (`W0101`).
- Se bajó `TaskGroup<T>::run()` a un CFG estructurado determinista para cualquier tipo de retorno `T` con primitivas de `CancelToken` en WASM/WASI y LLVM Nativo.
- Verificado con pruebas unitarias de `velo-rt-task`, `AT-22a..d`, `examples/structured_concurrency.velo` y paridad bit-a-bit WASM vs LLVM Nativo en `O0` y `O1` (**107/107** pruebas del workspace en verde, 0 advertencias de Clippy).

### M14 — `HashMap<K, V>` Determinista, Primitivas de `String`, Parsing Seguro y `std::text` (`VELO-SPEC-017`)
- Se añadió la colección determinista `HashMap<K, V>` con preservación del orden de inserción (`HashMap::<K, V>::new()`, `HashMap::new()`, `.insert()`, `.get()`, `.contains_key()`, `.remove()`, `.len()`, `.is_empty()`, `.keys()`, `.values()`) en tipos, resolver, monomorfizador, semántica (`E0313` para claves no soportadas), VELO IR + verificador, runtime WASM (`wasm_m14_runtime.rs`) y runtime LLVM `VELO_ABI_V0_3` (`runtime/ffi`).
- Se implementó hashing FNV-1a de 64 bits e igualdad idénticos en ambos backends sobre `String`, `Int64`, `Bool` y `Decimal` normalizado canónicamente (`1.0 == 1.00`), con rehash geométrico y compactación preservando el orden de inserción.
- Se añadieron primitivas deterministas de `String` (`.trim()`, `.starts_with()`, `.ends_with()`, `.to_upper()`, `.to_lower()`, `.split()`) prestando operandos sin moverlos, además de `Decimal::parse(s)` e `Int64::parse(s)` retornando `Result<T, Error>` con `AbiStatus::InvalidFormat (5)` y `AbiStatus::Overflow (1)`.
- Se creó `standard_library/core/text.velo` en VELO puro (`std::text`: `parse_decimal`, `parse_i64`, `is_blank`, `normalize_code`, `join`, `split_csv_line`, `parse_decimal_csv`).
- Se reforzó el análisis de liveness NLL en `compiler/ownership/src/lib.rs` para registrar lecturas vía `Borrow`/`BorrowField` sobre locales de referencia (cerrando conflictos `E0403` en llamadas de método sobre `&HashMap`/`&Vec`).
- Verificado con `AT-21a..d`, `examples/hashmap_and_text.velo` y paridad bit-a-bit WASM vs LLVM Nativo en `O0` y `O1` (**101/101** pruebas del workspace en verde, 0 advertencias de Clippy).

### M13 — Funciones de Primera Clase, Closures, Combinadores y Slices Seguros `&[T]` (`VELO-SPEC-016`)
- Se añadieron `TokenKind::Pipe` (`|`), tipos slice inmutables `&[T]`, tipos de función `fn(P1, ...) -> R`, sub-rangos `v[a..b]` / `s[a..b]` y literales *closure* (`|x| ...`, `|a: T, b: U| -> R { ... }`, `|| ...`) en lexer, parser, enlazador de módulos, monomorfizador, resolver (con captura libre incluyendo closures anidados) y verificador semántico.
- Se implementaron slices inmutables seguros (`&[T]`, `v.as_slice()`, `.len()`, `.is_empty()`, `.get()`, `s[i]`, `s[a..b]`, `for x in s`) con verificación obligatoria de límites que detiene determinísticamente con `AbiStatus::IndexOutOfBounds (9)` en ambos backends y procedencia de préstamos CFG/NLL (`E0403` ante mutación en conflicto, `E0404` ante retorno colgante).
- Se implementaron valores funcionales uniformes (`fn_ref + env_ptr`) tanto para funciones nombradas (vía thunks en caché) como para *closures* con captura por valor, garantizando Ownership Move (`E0402`), prohibición de capturar referencias/slices (`E0312`) y pureza *Default Deny* (`E0501`).
- Se implementaron los combinadores funcionales `.map()`, `.filter()` y `.fold()` sobre `Vec<T>` y `&[T]` (preservando seguridad Move y evaluación estricta izquierda-a-derecha).
- Se amplió el codificador binario WebAssembly (`wasm_bin.rs`) con secciones Table (4), Element (9) y `call_indirect`; se amplió el backend LLVM con `%VeloSlice`, `%VeloFn` y las primitivas aditivas `VELO_ABI_V0_3` (`velo_abi_v0_3_alloc`, `velo_abi_v0_3_vec_data_ptr`, `velo_abi_v0_3_slice_check_bounds`, `velo_abi_v0_3_slice_elem_ptr`); se actualizó `velo-fmt` para closures y slices.
- Verificado con `AT-20a..d`, `examples/closures_and_slices.velo` y paridad bit-a-bit WASM vs LLVM Nativo en `O0` y `O1` (**97/97** pruebas del workspace en verde, 0 advertencias de Clippy).

### M12 — Generics Monomorfizados, `trait` / `impl Trait for Type`, Trait Bounds y `VELO_ABI_V0_3` (`VELO-ADR-007`, `VELO-SPEC-015`)
- Se evolucionó aditivamente la ABI a **`VELO_ABI_V0_3` (`0x0000_0300`)** y `VELO IR v0.3.0`, reservando `AbiStatus::TaskCancelled = 11` y `AbiStatus::TaskFailed = 12` sin romper `0..=10`.
- Se implementaron declaraciones `trait` e `impl Trait for Type` (para structs, enums, tipos núcleo como `Decimal` e implementaciones genéricas condicionales `impl<T: Trait> Trait for Wrapper<T>`), con verificación estática: método faltante (`E0320`), firma/receptor/efecto incompatible o método inexistente (`E0321`) e implementación duplicada (`E0322`).
- Se implementó el monomorfizador determinista en tiempo de compilación (`compiler/driver/src/monomorph.rs`) para `struct`, `enum`, `fn` e `impl` genéricos con inferencia local (`E0324`), *turbofish* explícito (`::<T>`), validación de *trait bounds* (`E0323`), límite de profundidad (`E0325`) y soporte multi-archivo.
- Se añadió desreferencia explícita `*expr` para referencias a tipos `Copy` (rechazando movimientos desde referencias no-Copy con `E0402`) y soporte canónico en `velo-fmt` para parámetros genéricos y `*` unario.
- Se reemplazaron rutas locales fijas en scripts de benchmarks y pruebas por descubrimiento portable vía `PATH` / `$HOME`.
- Verificado con `AT-19a..d`, `examples/generics_and_traits.velo` y paridad bit-a-bit WASM vs LLVM Nativo en `O0` y `O1` (**92/92** pruebas del workspace en verde, 0 advertencias de Clippy).

---

## `v0.2.0` (Verificado — Hitos M7–M11)

### M11 — Interoperabilidad Nivel 1 (`extern "C"`, `--emit-c-header`, `--emit-web-bindings`) y Cierre `v0.2.0` (`VELO-SPEC-014`)
- Se implementaron importaciones `extern "C" { ... }` y exportaciones sin mangling `pub extern "C" fn ...` de extremo a extremo (lexer, parser, enlazador de módulos, resolver, semántica, IR, WASM con importaciones `"env"` y LLVM Nativo omitiendo `@main` en bibliotecas `.o`).
- Se impusieron contratos estrictos de frontera FFI Nivel 1: ABIs no soportadas emiten `E0601`; tipos no FFI-safe al cruzar `extern "C"` emiten `E0602` (permitiendo `Int64`, `Float64`, `Bool` como `velo_bool_t`/`int32_t` y `Unit`/`void`).
- Se integró el efecto *Default Deny* `ffi.unsafe` para llamadas `extern "C"` (`E0501`) restringido exclusivamente a `--profile systems` (`E0502`), habilitando además `unsafe` como segmento válido de rutas de efecto en el parser.
- Se añadieron `--emit-c-header <ruta.h>` (cabecera C99/C++11 con guardas y `VELO_ABI_VERSION`), `--emit-web-bindings <ruta>` (ES Module `.mjs` cero dependencias + `.d.ts` TypeScript), `--link <archivo.c|o|a>` repetible y salida de archivo objeto `.o` en `--target native`.
- Se elevó la versión del workspace y la CLI a **`0.2.0`**, se añadieron `examples/interop/` (`c_helper.c`, `c_calls.velo`, `velo_exports.velo`), se verificaron ejecuciones reales en C99 (`-std=c99 -Wall -Wextra -Werror`) y Node.js v24 en `AT-18a..c`, y se actualizaron los benchmarks reproducibles de `v0.2.0` (**87/87** pruebas en verde, 0 advertencias de Clippy).

### M10 — Colecciones Seguras (`Vec<T>`), Bucles `for`, `String` Dinámico, `Percentage`, `DynamicMoney` y `runtime/memory` (`VELO-SPEC-013`)
- Se implementó `Vec<T>` dinámico seguro (`[a, b, c]`, `[]`, `Vec::<T>::new()`, `.push()`, `.pop()`, `.get()`, `.len()`, `.is_empty()`) con verificación obligatoria de límites en `v[i]` y `v[i] = x` que detiene determinísticamente con `AbiStatus::IndexOutOfBounds (9)` en ambos backends (WASM y LLVM Nativo).
- Se integró semántica Move (`E0402`), verificación de mutabilidad (`E0401`) y prevención de invalidación de iteradores (`E0403` al mutar un vector dentro de `for x in xs`) para elementos primitivos, `Struct`, `String` y `DynamicMoney`.
- Se añadieron bucles `for i in start..end` (rango semiabierto) y `for item in col` con soporte completo de `break` y `continue`, además del formateo canónico en `velo fmt` para `..`, `[...]` y `v[i]`.
- Se añadieron operaciones de `String` dinámico (`+` prestando operandos sin moverlos, `.len()`, `.is_empty()`, `.contains()`).
- Se implementaron `Percentage` exacto (`Percentage::new`, `.value()`, `.as_ratio()`, `.of(amount, scale, mode)`) y `DynamicMoney` con verificación de divisa en runtime (`DynamicMoney::new`, `.currency()`, `.amount()`, `.add()`, `.sub()` retornando `Err` con `AbiStatus::CurrencyMismatch (6)` si las monedas difieren).
- Se implementó `runtime/memory` (`#![no_std]` sin `unsafe`: `BumpArena<'a>`, `AllocError`, crecimiento geométrico `next_capacity`) y las primitivas aditivas C-ABI `VELO_ABI_V0_2` de vectores y cadenas en `velo-rt-ffi`.
- Verificado con `AT-17a..d`, `examples/collections_and_for.velo` y paridad bit-a-bit WASM vs LLVM Nativo en `O0` y `O1` (84/84 pruebas del workspace en verde, 0 advertencias de Clippy).

### M9 — Módulos Multi-Archivo, `standard_library/core` y `velo.lock` (`VELO-SPEC-012`)
- Se añadió la sintaxis `import`: selectiva (`import std::math { abs_dec }`), calificada (`import billing::tax`) y con alias (`import std::finance as fin`).
- Se implementó `ModuleLoader` multi-archivo y enlazador AST sin colisiones preservando los `FileId`/`Span` originales de cada archivo en los diagnósticos.
- Se añadieron diagnósticos estáticos de módulos: módulo faltante (`E0204`), detección de ciclos (`E0205`), privacidad estricta `pub` (`E0206`) y verificación transitiva de efectos *Default Deny* entre módulos (`E0501`).
- Se creó la primera biblioteca estándar en VELO puro bajo `standard_library/core`: `std::math` y `std::finance`.
- Se añadieron dependencias locales `path` en `velo.toml`, generación y verificación de `velo.lock` con SHA-256 (`velo lock [--check]`) y soporte multi-archivo en `velo check/build/run/test`.
- Verificado con `AT-16a..c`, `examples/stdlib_finance.velo` y paridad bit-a-bit WASM/LLVM (77/77 pruebas en verde).

### M8 — Enums Algebraicos (ADTs), `Option<T>` de Primera Clase y `match` Exhaustivo (`VELO-SPEC-011`)
- Se implementaron declaraciones `enum` con variantes unitarias y con múltiples payloads, bloques `impl Enum` y detección de recursión mutua struct↔enum (`E0311`).
- Se implementó `Option<T>` ejecutable (`Some`, `None`, `.is_some()`, `.is_none()`, `.unwrap()` con `AbiStatus::UnwrapNone = 10` y `.unwrap_or()`).
- Se implementó `match` sobre `enum`, `Option<T>`, `Result<T, E>`, `Bool`, `Int*` y `String` con verificación obligatoria de exhaustividad (`E0310`) y advertencias de brazos inalcanzables (`W0102`).
- Se implementó igualdad UTF-8 exacta (`==` / `!=`) sobre `String` (prestando operandos sin moverlos) tanto en WASM (`str_eq`) como en LLVM (`velo_abi_v0_2_str_eq`).
- Se actualizó `find_native_runtime_lib` para elegir siempre el `libvelo_rt_ffi.a` más reciente.
- Verificado con `AT-15a..d` y `examples/enums_and_match.velo`.

### M7 — `struct` Nominales, `impl`, Tuplas, Licencia Dual y `VELO_ABI_V0_2` (`VELO-ADR-006`, `VELO-SPEC-010`)
- Se unificó la licencia del repositorio y workspace bajo licencia dual **`MIT OR Apache-2.0`** (`VELO-ADR-006`).
- Se evolucionó aditivamente la ABI a **`VELO_ABI_V0_2` (`0x0000_0200`)** conservando `AbiStatus 0..=8` y reservando `IndexOutOfBounds = 9`.
- Se implementaron `struct` nominales, literales con shorthand y evaluación estricta izquierda-a-derecha, lectura/mutación de campos anidados, encadenamiento multilínea `.metodo()`, bloques `impl` (`Self`, funciones asociadas, `self`, `&self`, `&mut self`) y tuplas tipadas (`.0`, `.0.1`).
- Se implementó semántica de valor plana inline y mutación in-place vía `&mut` en ambos backends (WASM `mem_copy`/`mem_clone` y LLVM `%VeloStruct_*` + `Result` genérico `{ i32, i32, T }`), además de reglas Copy/Move estructurales y diagnósticos `E0309`/`E0311`/`E0312`.
- Verificado con `AT-14a..d` y `examples/structs_and_impl.velo`.

---

## `v0.1.0` (Línea Base Verificada en `main`)

- **Interoperabilidad WebAssembly en Navegador:** Exportación automática de `pub fn` en binarios `.wasm` y calculadora financiera HTML+WASM [`examples/web/`](examples/web/index.html) (`invoice.velo` → `invoice.wasm` de 5.7 KB, funcional por HTTP y directamente vía `file://`).
- **M6 (`VELO-SPEC-009`):** `velo new`, `velo init`, corredor nativo `velo test`, formateador canónico idempotente `velo fmt [--check]` y VPM `velo.toml` + SHA-256 FIPS 180-4.
- **M5 (`VELO-SPEC-008`):** Analizador transitivo de efectos *Default Deny* (`E0501`, `E0502`), perfiles (`easy`, `pro`, `systems`) y backend nativo oficial LLVM IR (`--target native`, `--emit-llvm`) con paridad bit-a-bit respecto a WASM.
- **M4 (`VELO-SPEC-008`):** Verificador de Ownership y Borrowing sobre CFG con NLL (`E0402–E0404`) y propagación real de `?` sobre `Result<T, E>`.
- **M0–M3 (`VELO-ADR-001..005`, `VELO-SPEC-001..007`):** Compilador bootstrap en Rust sin dependencias externas, motor decimal financiero `#![no_std]` de 128 bits base-10, `VELO IR` + verificador obligatorio, constant folding exacto, backend WASM/WASI sin dependencias y benchmarks reproducibles.
