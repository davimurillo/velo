# VELO-SPEC-045: Regiones de Memoria por Bucle en WASM

- **ID:** `VELO-SPEC-045`
- **Versión:** `0.10.0-dev`
- **Estado:** `TESTED`
- **Dependencias:** `VELO-SPEC-041` (`Decimal` desempaquetado en WASM), `VELO-SPEC-042` (regiones por llamada)

## 1. Propósito

`VELO-SPEC-042` libera lo que reserva una función al retornar. Un bucle largo que crea textos, estructuras o `Result` en cada vuelta seguía acumulándolos hasta que terminaba la función que lo contiene, y podía agotar los 4 GiB direccionables.

## 2. Diseño (`compiler/codegen/src/wasm_loop.rs`)

Al entrar en el bucle se anota el tope de la memoria. Al final de una vuelta, lo reservado dentro del bucle está muerto salvo lo que alcanzan las variables que se leerán después. Esas variables se copian a la marca y el resto se libera y se pone a cero.

### 2.1 Cuándo se libera

Solo al acumular `8 MiB` más el doble de lo que sobrevivió la última vez. Así lo copiado es siempre proporcional a lo reservado, y una vuelta normal solo paga una comparación.

### 2.2 Cuándo se aplica

Nada anterior al bucle puede apuntar a memoria reservada dentro. Cada instrucción que guarda un puntero (`push`, asignar un campo, una llamada con `&mut`…) debe hacerlo en una variable propia, que se mueve al final de la vuelta o ya no se usa. Además:

- Las variables que se mueven son escalares, `Decimal`, `String`, `DynamicMoney`, `enum` con datos escalares, o `Vec`, `Option`, `Result`, tuplas y `struct` no recursivos formados por ellos.
- Ninguna referencia tomada antes del bucle a una variable que se mueve sigue en uso.
- Una variable que se modifica en su sitio no comparte memoria con otra. Solo cuentan los valores recién creados o movidos.
- No hay FFI, punteros crudos, `Arena`, `CancelToken`, closures ni llamadas indirectas.

Si algo no se cumple, el bucle se compila como antes.

### 2.3 Relación con `VELO-SPEC-041`

En la copia especializada, los `Decimal` en registros no se mueven y sus copias empaquetadas se olvidan. Al pasar a la copia genérica se empaquetan, quizá dentro de la región, así que esta los mueve también.

## 3. Resultados

| Programa (3 millones de vueltas) | `v0.9.0` | Ahora |
|---|---:|---:|
| `Result`, `struct` y textos | `169 MB` | `28 MB` |
| Lo mismo, guardando una línea de cada 30.000 en un `Vec` | `251 MB` | `28 MB` |

`veloc` compilándose a sí mismo pasa de `1.240 MB` a `172 MB`. El tiempo no cambia en estos programas, en `veloc` ni en los benchmarks del repositorio. Con un umbral de `64 KiB`, `veloc` tardaba un 30-40 % más a cambio de solo `40 MB` menos.

## 4. Límites conocidos

- Un bucle que modifica un `HashMap` que sigue vivo, o que guarda textos o elementos a través de un parámetro `&mut`, no libera nada.
- Los textos que comparten memoria (por ejemplo, varios `trim` de un mismo texto) se copian por separado al moverlos.
- `veloc` (`codegen_wasm.velo`) todavía no emite regiones.

## 5. Criterios de Aceptación (`AT-46a..d`)

- `AT-46a`: un bucle que reserva 6 GiB en total termina.
- `AT-46b`: acumuladores de cada tipo sobreviven en bucles anidados con `continue` y `break`.
- `AT-46c`: el paso al motor exacto a mitad de un bucle conserva los valores.
- `AT-46d`: la memoria compartida (`&mut`, `HashMap`) no se libera.
