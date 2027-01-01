# VELO-SPEC-047: Un Solo Dueño por Colección

- **ID:** `VELO-SPEC-047`
- **Versión:** `0.10.0-dev`
- **Estado:** `TESTED`
- **Dependencias:** `VELO-SPEC-038` (ownership en `veloc`), `VELO-SPEC-046` (copias independientes)

## 1. Regla

`Vec`, `HashMap`, `HashSet` y `Box` se guardan como un puntero a su memoria. Leer uno desde un campo, un elemento o el contenido de un `Option` no copia esa memoria: da una **vista**, y el dueño sigue siendo el original.

| Uso de la vista | Resultado |
|---|---|
| Leerla (`let fila = t[0]`, `for fila in t`, `match`) | permitido, sin coste |
| Guardarla donde se puede cambiar (`let mut`, asignar, pasar por valor, `push`, `return`) | sale del dueño, que ya no se puede usar: `E0402` |
| Cambiar el dueño con la vista en uso | `E0403` |
| Usar la misma dos veces en una operación (`f(s.v, s.v)`) | `E0402` |
| Sacarla de una referencia o de la captura de un *closure* | `E0402` |

Sacar un campo de una variable propia no afecta a los demás: tras `let mut a = s.v`, `s.w` se puede usar, y `s.v = [1]` lo vuelve a llenar. Un elemento sacado de un `Vec` inutiliza el `Vec` completo.

Una función que se queda con la colección que recibe no se puede pasar como valor a `.map()` o `.filter()`, que entregan elementos que siguen en la lista.

## 2. Alternativas

- `x.clone()`: copia independiente de cualquier valor salvo `&mut [T]`, `Arena`, `TaskGroup` y `TaskReport` (`E0301`). Un método `clone` propio tiene prioridad.
- `t[i].push(x)`, `t[i].campo.push(x)`, `t[i].metodo()` y `&mut t[i]`: cambian el elemento en su sitio. La raíz debe ser `let mut` o `&mut`. `let mut r = &x` no basta (`E0401`).

`t[i].campo = x` todavía no se admite en `velo`.

## 3. Implementación

- **`velo`:** la regla está en `compiler/ownership/src/sharing.rs`. `VecElemRef` y `SliceElemRef` dan la dirección de un elemento. `VecCopy` copia los bytes de un `Vec`. `.clone()` genera una función por tipo (`__clone_N`), así que admite tipos recursivos; un valor sin colecciones se copia sin llamar a ninguna.
- **`veloc`:** la regla está en `veloc/src/sharing.velo`. Las `struct` y tuplas con textos se copian al guardarlas desde un campo, un elemento, un `for` o un `match`.

La regla no genera código: solo trabaja al compilar.

## 4. Coste

| Medida | Antes | Ahora |
|---|---|---|
| Cuatro programas de bucles largos en WASM | | igual (±2 %), en 1 MiB |
| 10 millones de `push` en una lista de listas, WASM | 131 ms, 196 MB | 128 ms, 170 MB |
| `veloc` se compila a sí mismo (nativo) | 449 ms | 475 ms |
| `velo check` de `veloc` | 327 ms | 339 ms |

## 5. Pruebas

`tests/semantics/exclusive_collections_acceptance.rs` (`AT-48a`–`AT-48e`). Además se compararon programas aleatorios con un modelo en el que cada copia es independiente: ninguno de los aceptados compartía memoria en WASM, en nativo ni en `veloc`.

## 6. Límites

En nativo, la memoria de una copia hecha en un bucle no se libera hasta que termina el programa: 200.000 copias de una lista de 1.000 enteros ocupan `4,9 GB` (`9 MB` en WASM).

`v.push(v[0])` es `E0403` en `velo`; `veloc` lo acepta y da el resultado correcto.
