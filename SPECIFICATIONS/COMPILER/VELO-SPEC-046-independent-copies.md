# VELO-SPEC-046: Copias Independientes de `struct` y Tuplas `Copy`

- **ID:** `VELO-SPEC-046`
- **Versión:** `0.10.0-dev`
- **Estado:** `TESTED`
- **Dependencias:** `VELO-SPEC-034` (tipos compuestos en `veloc`), `VELO-SPEC-038` (ownership en `veloc`)

## 1. Regla

Leer por valor una `struct` o tupla `Copy` da una copia: cambiarla nunca cambia el original. Una referencia `&mut` nunca se copia: cambiar lo que apunta sí cambia el original.

En WASM ambas se guardan como un puntero a sus campos, así que compartir el puntero rompe la regla.

## 2. `velo` (`compiler/codegen/src/lib.rs`)

`ResultUnwrap` copia el contenido `Copy`, como ya hacían las demás lecturas. Afectaba a `unwrap()` y a `?`. La copia se omite si el `Result` es el valor sin nombre de una llamada que acaba de construirlo (`wasm_copy.rs`): nadie más puede verlo.

## 3. `veloc` (`veloc/src/ir.velo`)

`lower_expr` copia el valor cuando la expresión se usa por valor y su resultado es algo ya guardado: una variable, un campo, un elemento o el contenido de un `Option`, `Result`, `enum` o `Box`. Los campos que son `struct` o tupla se copian también. No se copia:

- lo que se toma prestado (`&x`, `&mut x`, el receptor de un método, la base de `x.campo`);
- lo recién creado (un literal o el resultado de una llamada);
- la variable propia que devuelve `return`.

El contenido de un `Option` o `enum` no se puede modificar en su sitio, así que basta con copiarlo al extraerlo.

### 3.1 Referencias

Los tipos del IR de `veloc` no distinguen `T` de `&mut T`. Cada valor, variable y resultado de función lleva una marca: es una referencia (`1`) o contiene referencias (`2`). La marca nace en `&`, `&mut`, `as_mut()` y los tipos escritos, y se propaga por cada instrucción. Lo marcado no se copia.

## 4. Coste

Compilar `veloc` con `veloc` tarda lo mismo (`0.43 s`). En `velo`, 20 millones de `leer(i).unwrap()` no tardan más que antes de la corrección.

## 5. Pruebas

`tests/semantics/copy_values_acceptance.rs` (`AT-47a`, `AT-47b`) ejecuta cada programa en WASM, en nativo y compilado por `veloc`.

## 6. Límites

Una `struct` con una colección dentro no se copia al leerla. `VELO-SPEC-047` impide que el programa la comparta.
