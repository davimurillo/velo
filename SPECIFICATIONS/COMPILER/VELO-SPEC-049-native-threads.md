# VELO-SPEC-049: Varios Hilos en Nativo

- **ID:** `VELO-SPEC-049`
- **Versión:** `0.10.0-dev`
- **Estado:** `TESTED`
- **Dependencias:** `VELO-SPEC-018` (`TaskGroup<T>`), `VELO-SPEC-047` (un solo dueño), `VELO-SPEC-048` (zona de memoria)

## 1. Propósito

Un programa nativo usaba un solo núcleo. Ahora `.map`, `.filter` y `TaskGroup::run` reparten sus llamadas entre los núcleos cuando eso ahorra tiempo. El programa no cambia y su resultado tampoco.

## 2. Qué se garantiza

El resultado es el de un solo hilo: mismo orden, mismos errores y mismas cancelaciones.

- Los hilos adelantan llamadas; el principal recoge los resultados en orden. El principal solo ejecuta una llamada cuando todas las anteriores han terminado.
- Si una llamada falla (división entre cero, `assert`, desbordamiento), ese hilo se aparta. El error ocurre cuando el principal llega a esa llamada, y solo si llega.
- Con `fail_fast`, lo que hicieron las tareas posteriores a la que falló se descarta.

## 3. Qué puede ir a otro hilo (`compiler/codegen/src/llvm_region/batch.rs`)

Una función, junto con todo lo que llama, debe cumplir:

- No tiene efectos: no imprime, no usa archivos, red, reloj, azar, entorno, punteros, `Arena` ni código externo.
- No modifica lo que capturó ni lo que recibe. Las colecciones que crea son suyas.
- Su resultado se puede copiar: números, `Decimal`, textos, `Vec`, `struct`, tuplas, `Option` y `Result`. No `HashMap` ni `Box`.

Si no se sabe al compilar qué función se llamará, el programa lo comprueba al ejecutar. Los lotes dentro de otro lote van en un solo hilo.

## 4. Cuándo merece la pena (`runtime/ffi/src/parallel.rs`)

Cada punto del programa recuerda cuánto costó una llamada. La primera vez se miden las primeras llamadas.

- Se reparte si una llamada cuesta más de unos `20 ns` y el total más de `150 µs`, con un hilo por cada `50 µs` de trabajo.
- Las tareas de un `TaskGroup` no se pueden medir antes, así que los hilos se suman si el grupo sigue en marcha tras `50 µs`.
- Si repartir no ahorró tiempo, ese punto vuelve a un solo hilo durante varias ejecuciones.

Los hilos se crean la primera vez que hacen falta y se reutilizan. Hay tantos como núcleos; `VELO_THREADS=n` fija el máximo, y `VELO_THREADS=1` lo desactiva. Con un solo núcleo nunca se crea ninguno.

## 5. Memoria

Cada hilo tiene su propia zona (`VELO-SPEC-048`), así que reservar memoria no necesita bloqueos. Cada llamada deja en ella solo su resultado. El principal copia los resultados a su zona.

Un programa que no crea hilos no paga nada: el límite de la zona principal, que ya se leía en cada reserva, queda vacío al crear el primero.

Se usan los hilos del sistema (pthread) directamente: los de la librería de Rust añadían `480 KB` a cada programa. El código para repartir ocupa unos `6 KB`, y solo en los programas que lo usan.

## 6. Resultados

Apple M2 Max, 12 núcleos, mediana de 9 ejecuciones:

| Programa | 1 hilo | 2 | 4 | 8 | 12 |
|---|---:|---:|---:|---:|---:|
| `map` con `struct`, textos y cálculo | `669 ms` | `352 ms` | `180 ms` | `94 ms` | `72 ms` |
| `TaskGroup` de 40 tareas | `406 ms` | `219 ms` | `121 ms` | `69 ms` | `58 ms` |
| `map` que crea 300.000 textos cortos | `214 ms` | `167 ms` | `90 ms` | `105 ms` | `91 ms` |
| `map` y `filter` de una suma | `170 ms` | `169 ms` | `170 ms` | `170 ms` | `170 ms` |

El último no se reparte: cada llamada cuesta menos que recoger su resultado.

## 7. Pruebas

La librería sin optimizar reparte siempre que se permite y llena de basura la memoria de los hilos al terminar cada lote, así que toda la suite lo ejercita.

- `tests/precision/native_threads_acceptance.rs`: `AT-50a` (mismo resultado con cualquier número de hilos), `AT-50b` (errores en orden), `AT-50c` (reglas de `TaskGroup`), `AT-50d` (las funciones con estado no se reparten).
- Programas aleatorios comparados con WASM y con 1, 2, 5 y 16 hilos.
- Los mismos programas con ThreadSanitizer, sin accesos simultáneos. Romper a propósito la copia de resultados, el orden de los errores o la publicación de un resultado se detecta.

## 8. Límites

- WASM y los programas que exportan funciones a C siguen en un hilo. Windows también, porque no tiene zona de memoria.
- `.fold` no se reparte: cada paso depende del anterior.
- Las llamadas adelantadas consumen procesador aunque su resultado se descarte. Una tarea que no termina nunca, posterior a una que falla, antes no se ejecutaba; ahora el programa la espera.
- Una recursión demasiado profunda en una llamada adelantada termina el programa aunque su resultado se fuera a descartar. Cada hilo tiene `16 MB` de pila.
- Los resultados de un lote ocupan memoria dos veces hasta que se recogen.
