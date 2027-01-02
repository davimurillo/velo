# VELO-SPEC-048: Liberación de Memoria en Nativo

- **ID:** `VELO-SPEC-048`
- **Versión:** `0.10.0-dev`
- **Estado:** `TESTED`
- **Dependencias:** `VELO-SPEC-042` (regiones por llamada), `VELO-SPEC-045` (regiones en bucles), `VELO-SPEC-047` (un solo dueño)

## 1. Propósito

El código nativo pedía cada bloque al sistema y no lo devolvía hasta terminar. Un bucle que copiaba una lista 200.000 veces usaba más de `4 GB`.

## 2. Zona de memoria (`runtime/ffi/src/region.rs`)

Al empezar, `main` reserva un rango de direcciones (`64 GiB`, o la mitad sucesivamente hasta `1 MiB` si el sistema no lo da). Solo se ocupa la memoria que se toca. Cada reserva avanza un tope, siempre múltiplo de 16. Una lista crece en su sitio si no se reservó nada después de ella.

Liberar es bajar el tope. Lo liberado se pone a cero: no quedan datos antiguos en memoria y toda reserva empieza a cero.

La zona no tiene bloqueos. Un programa que exporta funciones `extern "C"` no la usa, porque C podría llamarlas desde varios hilos; tampoco una biblioteca sin `main`. Si el rango no se puede reservar o se llena, cada bloque se pide por separado y no se libera, como antes.

## 3. Cuándo se libera (`compiler/codegen/src/llvm_region.rs`)

El análisis es el de WASM, compartido: al volver de una función cuyas reservas mueren con ella, salvo el resultado (`VELO-SPEC-042`), y al final de una vuelta de un bucle al alcanzar el límite (`VELO-SPEC-045`, con los mismos límites).

Los valores nativos viajan en registros, así que solo se mueven los textos y las listas a los que apuntan. Una función por tipo (`velo_region_move_N`) los copia al tope y ajusta sus punteros; después todo baja a la marca. Una lista sin punteros y anterior al bucle no se copia.

## 4. Resultados

En Linux, con la memoria del proceso limitada a `12 MB`, un bucle de 3 millones de textos termina bien.

Nativo, mediana de 11 ejecuciones con la librería optimizada:

| Programa | Antes | Ahora |
|---|---:|---:|
| 200.000 copias de una lista de 1.000 | `618 ms`, `4.557 MB` | `63 ms`, `2 MB` |
| 3 millones de textos | `104 ms`, `98 MB` | `64 ms`, `2 MB` |
| 200 listas de 100.000 | `151 ms`, `373 MB` | `125 ms`, `3 MB` |
| `push` en lista de listas, 10 millones | `87 ms`, `187 MB` | `86 ms`, `217 MB` |
| `veloc` se compila a sí mismo | `411 ms`, `1.486 MB` | `318 ms`, `222 MB` |

Los programas que no reservan memoria en bucles no cambian.

## 5. Pruebas

El compilador sin optimizar libera en cuanto puede, y la librería sin optimizar llena lo liberado con `0xA5`, así que toda la suite y la comparación con programas aleatorios ejercitan la liberación. Romper a propósito cada una de las tres partes que mueven valores hace fallar la mayoría de esos programas.

`tests/precision/native_regions_acceptance.rs`: `AT-49a` (memoria constante), `AT-49b` (lo que sigue en uso sobrevive), `AT-49c` (sin zona si se exportan funciones), `AT-49d` (el mismo programa se compila siempre igual).

## 6. Límites

- No libera en los bucles que modifican un `HashMap` que sigue en uso, ni con closures, `Arena` o código externo. La memoria interna de un `HashMap` no está en la zona.
- Un bucle que solo llena colecciones puede ocupar algo más que antes mientras las mueve.
- Un Linux configurado para no prometer más memoria de la que tiene (`overcommit_memory=2`) cuenta el rango reservado como usado.
