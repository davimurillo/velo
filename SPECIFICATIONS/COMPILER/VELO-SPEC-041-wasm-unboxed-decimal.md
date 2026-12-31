# VELO-SPEC-041: `Decimal` Desempaquetado en WASM

- **ID:** `VELO-SPEC-041`
- **Versión:** `0.9.0`
- **Estado:** `TESTED`
- **Dependencias:** `VELO-SPEC-004` (motor de precisión), `VELO-SPEC-005` (VELO IR), `VELO-SPEC-039` (motor nativo)

## 1. Propósito

En el backend WASM un `Decimal` es un puntero a un registro inmutable de 24 bytes, y la memoria del módulo no se libera. Cada `+`, `-`, `*` o `div_round` reservaba un registro, con dos efectos:

- **Memoria:** 5 millones de iteraciones del Benchmark 2b ocupaban 489 MB, 20 millones 1,9 GB, y 30 millones agotaban la memoria direccionable y **abortaban el programa**.
- **Velocidad:** 195 ms frente a 7,7 ms del backend nativo.

## 2. Diseño

### 2.1 Constantes estáticas

Cada `Decimal` constante es un registro en el segmento de datos (deduplicado por signo, magnitud y escala). Usarlo no reserva memoria.

### 2.2 Copia especializada (`compiler/codegen/src/wasm_unbox.rs`)

Los `Decimal` intermedios viven en locales WASM como mantisa `i64` con signo, `|m| ≤ 2^62 − 1`, más una escala. La escala es **estática** si `dec_scale_hints` la infiere y **dinámica** (un local `i32`) si no. A diferencia del plan nativo (`VELO-SPEC-039` §2.5), los operandos empaquetados (parámetros, campos, elementos de `Vec`) también se aceptan: se leen al usarlos, con comprobación de rango.

- **Se desempaquetan:** constantes, `+`, `-`, `*`, negación, `Decimal::from_i64`, `div_round`/`round` con escala y modo constantes (y su `unwrap`), `Money`/`Rate` construidos a partir de ellos, y las locales que reciben alguno de esos valores y nunca se prestan ni se asignan por campo.
- **Comprobaciones por operación:** alineación de escalas con diferencia `≤ 18`, resultado dentro de `±(2^62 − 1)`, escala del producto `≤ 38`, divisor distinto de cero. En ese rango el motor nunca normaliza ni falla, así que magnitud, escala y signo coinciden con los suyos.
- **Uso genérico** (imprimir, retornar, pasar como argumento, guardar en una estructura): el valor se empaqueta en ese momento y la caja se reutiliza, también entre iteraciones si la local no cambia.
- **Cuándo se aplica:** solo si algún resultado aritmético lo consume otra operación desempaquetada, y hasta 4.000 instrucciones por función.

### 2.3 Desoptimización

La función se emite dos veces en el mismo bucle de despacho: la copia especializada y la genérica (el código de siempre). Si una comprobación falla, se empaquetan los valores vivos y las locales, y la ejecución continúa en la copia genérica justo antes de la instrucción que falló. El motor exacto de 512 bits la vuelve a ejecutar, con el mismo resultado o el mismo *trap*. No se regresa a la copia especializada durante esa llamada.

## 3. Resultados

| Benchmark (WASM/WASI) | Operaciones | `v0.8.0` | `v0.9.0-dev` | Memoria máxima |
|---|---:|---:|---:|---:|
| 2b | 5,000,000 tx | 195.20 ms | **22.82 ms** | 489 MB → 9 MB |
| 3b | 2,000,000 | 82.29 ms | **12.64 ms** | 185 MB → 9 MB |
| 2 | 50,000 tx | 8.45 ms | **6.58 ms** | — |
| 3 | 20,000 | 7.11 ms | **5.91 ms** | — |

Detalles y método en `benchmarks/RESULTS.es.md`. El código WASM crece `~0.8 KB` en los programas pequeños; el punto fijo de `veloc` se mantiene (`1,073,922 B`).

## 4. Límites conocidos

- Tras una desoptimización, y en los valores que cruzan llamadas o se guardan en colecciones, cada `Decimal` sigue reservando 24 bytes que no se liberan.
- `veloc` (`codegen_wasm.velo`) todavía emite `Decimal` siempre empaquetados: los programas compilados con `veloc` dan el mismo resultado, pero sin esta mejora.

## 5. Criterios de Aceptación (`AT-44a..d`)

- `AT-44a`: un bucle contable de 30 millones de iteraciones termina en WASM con el total exacto.
- `AT-44b`: la desoptimización a mitad de un bucle conserva todo el estado (paridad con nativo).
- `AT-44c`: escalas dinámicas (parámetros, `Vec`, ramas), `Money` y usos empaquetados dentro de bucles coinciden con nativo.
- `AT-44d`: los 6 modos de redondeo con signos, empates y 4 escalas coinciden con nativo; un divisor cero termina en error en ambos.

**Fuzzing diferencial (fuera de la suite):** 4.100 programas aleatorios dan la misma salida, código de salida y error que el compilador anterior; 500 de ellos se compararon también con el backend nativo. Tres fallos introducidos a propósito (cota de la multiplicación, estado perdido al desoptimizar y caja obsoleta) fueron detectados.
