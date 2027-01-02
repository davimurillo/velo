# VELO-SPEC-050: Archivos, Textos y Dispositivos sin Copias de Más

- **ID:** `VELO-SPEC-050`
- **Versión:** `0.10.0-dev`
- **Estado:** `TESTED`
- **Dependencias:** `VELO-SPEC-022` (`std::fs`, `std::io`), `VELO-SPEC-045` y `VELO-SPEC-048` (liberación de memoria), `VELO-SPEC-047` (un solo dueño)

## 1. Punteros a dispositivos

En nativo, cada `read()` y `write()` de un puntero ocurre, y en el orden escrito (`load volatile`, `store volatile`). Antes, el optimizador podía quitar escrituras repetidas o lecturas cuyo valor parecía conocido. En un registro de un dispositivo, cada acceso cuenta.

No son operaciones atómicas ni ordenan los accesos entre hilos.

## 2. Programas que no cambian

- **Leer un archivo:** los bytes van directamente a su memoria final.
- **`String::from_utf8`:** el texto reutiliza la memoria de los bytes si nadie más puede llegar a ellos: un valor recién creado, o una variable que solo recibió valores así y que se mueve en la llamada. En otro caso, como `from_utf8(v[0])`, copia.
- **`split`:** busca el separador de 8 en 8 bytes o más.
- **`write_string`:** no copia el texto antes de escribirlo.
- **Devolver un texto o una lista grande (nativo):** se mueve como mucho una vez.
- **`push` en WASM:** si no hay nada detrás de la lista, crece sin copiarse.

Un texto puede empezar antes de la marca de una zona y llegar dentro de ella. La liberación mira dónde acaba, no dónde empieza.

## 3. Archivos por partes (`std::fs`)

| Función | Uso |
|---|---|
| `open_read(path)` | Abre para leer: `Reader` |
| `Reader.read(&mut [UInt8])` | Lee lo que haya; `0` es el final |
| `Reader.read_line()` | `Some(línea)` o `None` al final |
| `create(path)`, `append(path)` | Abre para escribir: `Writer` |
| `Writer.write`, `write_line`, `write_bytes` | Escribe agrupando |
| `Writer.flush()` | Envía lo pendiente |
| `close()` | Cierra; en `Writer`, envía antes lo pendiente |
| `buffer(n)` | `n` bytes en cero, para `read` |

- La memoria no depende del tamaño del archivo. Cada `Reader` o `Writer` usa 16 KB.
- `read` no espera a llenar el bloque: un dispositivo o una tubería entregan sus datos según llegan.
- Usar un archivo cerrado es un error al compilar (`E0402`).
- Se aplican los mismos efectos (`fs.read`, `fs.write`) y permisos (`--allow-fs`) que al archivo completo.

## 4. Salida agrupada (`std::io`)

`output()` da un `Output` con `write`, `write_line`, `write_bytes`, `flush` y `close`. `print` sigue escribiendo cada línea al momento, para que un corte de energía no pierda mensajes.

## 5. Límites

- Si un programa termina sin `flush` ni `close`, se pierde lo pendiente de `Writer` y `Output`. El compilador no avisa.
- Un archivo sin cerrar sigue abierto hasta que el programa termina.
- `veloc` todavía no tiene las funciones de los apartados 3 y 4.
- La red no forma parte de esta especificación.

## 6. Verificación

`tests/precision/io_copies_acceptance.rs` (AT-51a a AT-51f), en WASM y nativo.
