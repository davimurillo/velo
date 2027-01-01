# VELO-SPEC-042: Regiones de Memoria por Llamada en WASM

- **ID:** `VELO-SPEC-042`
- **Versión:** `0.9.0`
- **Estado:** `TESTED`
- **Dependencias:** `VELO-SPEC-005` (VELO IR), `VELO-SPEC-041` (`Decimal` desempaquetado en WASM)

## 1. Propósito

La memoria de un módulo WASM solo crece. Cada `Decimal` que entraba o salía de una función reservaba 24 bytes que no se liberaban, y un bucle con 30 millones de llamadas agotaba los 4 GiB direccionables y **abortaba el programa**.

## 2. Diseño (`compiler/codegen/src/wasm_region.rs`)

Quien llama anota el tope de la memoria antes de la llamada. Al volver, mueve el resultado a esa marca y libera el resto. La memoria liberada se pone a cero.

### 2.1 Cuándo se aplica

Solo si la función llamada no puede dejar en ningún otro sitio una referencia a lo que reserva:

- Sus parámetros son escalares, `Decimal`, textos, estructuras, colecciones movidas o préstamos inmutables. Se excluyen `&mut`, slices mutables, punteros, `Arena`, `CancelToken` y funciones.
- Ni ella ni las funciones a las que llama usan FFI, punteros crudos ni `Arena`. Una llamada indirecta cuenta como si pudiera llegar a cualquier función.
- Su resultado es escalar, `Decimal`, `String`, `DynamicMoney`, un `enum` con datos escalares, o una `Option`, `Result`, tupla o `struct` formada por ellos.
- Reserva memoria; si no, no hay nada que liberar.

### 2.2 Mover el resultado

Cada tipo de resultado con punteros tiene una función auxiliar que copia lo alcanzable por encima de la marca, con los punteros ya ajustados a su posición final, y desplaza la copia a la marca. Una estructura recibida como argumento y devuelta con campos nuevos se corrige en su sitio.

### 2.3 Relación con `VELO-SPEC-041`

Los argumentos desempaquetados se empaquetan dentro de la región. Un resultado `Decimal` se lee a registros antes de liberar, así que la llamada no deja nada. Si no cabe en un registro, se conserva empaquetado y la ejecución sigue en la copia genérica **después** de la llamada, que nunca se repite.

## 3. Resultados

| Programa | Antes | Ahora |
|---|---:|---:|
| 30 millones de llamadas `Decimal → Decimal` | aborta tras `2,1 GB` | `0,42 s`, `18 MB` |
| 3 millones de vueltas con `Result`, textos y `struct` | `1.362 MB` | `476 MB` |

`veloc` se compila a sí mismo en el mismo tiempo y con el mismo binario resultante.

## 4. Límites conocidos

- El resultado de cada llamada (texto, `struct`, `Result`) permanece hasta que retorna la función que la hizo. Un bucle largo que crea esos valores sigue acumulando memoria.
- Las funciones con parámetros `&mut` o que devuelven colecciones no liberan nada.
- `veloc` (`codegen_wasm.velo`) todavía no emite regiones.

## 5. Criterios de Aceptación (`AT-45a..c`)

- `AT-45a`: 30 millones de llamadas con `Decimal` terminan con el total exacto.
- `AT-45b`: textos, estructuras, opciones, resultados, valores movidos, recursión y colecciones coinciden con nativo.
- `AT-45c`: un resultado que no cabe en un registro continúa después de la llamada, sin repetirla.
