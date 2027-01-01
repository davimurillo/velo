# VELO-SPEC-017: `HashMap<K, V>` Determinista, Primitivas de `String`, Parsing Seguro y `std::text` (`v0.3.0`)

- **ID:** `VELO-SPEC-017`
- **Versión:** `0.3.0`
- **Estado:** `VERIFIED`
- **Dependencias:** `VELO-ADR-007`, `VELO-SPEC-003`, `VELO-SPEC-004`, `VELO-SPEC-005`, `VELO-SPEC-008`, `VELO-SPEC-012`, `VELO-SPEC-013`, `VELO-SPEC-016`

## 1. Propósito

Especificar la colección asociativa segura y determinista `HashMap<K, V>`, las primitivas deterministas de manipulación de cadenas (`trim`, `starts_with`, `ends_with`, `to_upper`, `to_lower`, `split`), las conversiones explícitas seguras desde texto (`Decimal::parse`, `Int64::parse` retornando `Result`) y el módulo estándar `std::text` escrito en VELO puro, garantizando paridad bit-a-bit entre WebAssembly/WASI y LLVM Nativo.

## 2. Colección Determinista `HashMap<K, V>`

### 2.1 Tipos de Clave (`K`) y Valor (`V`)
- **Claves soportadas (`K`):** `String`, `Int64`, `Bool` y `Decimal`.
  - Para `Decimal`, el hash y la igualdad utilizan equivalencia numérica canónica exacta (p. ej. `1.0` y `1.00` representan la misma clave).
  - Cualquier otro tipo como clave (incluyendo `Float64`, `Vec<T>`, structs, slices o funciones) se rechaza estáticamente con **`E0313`**.
- **Valores soportados (`V`):** cualquier tipo concreto de VELO (primitivos, `Decimal`, `String`, `Money<C>`, `DynamicMoney`, `struct`, `enum`, `Option<T>`, `Vec<T>`, `&[T]`, `fn(...) -> ...`, `HashMap` anidado).

### 2.2 Determinismo entre Plataformas
- Función hash determinista **FNV-1a de 64 bits** (`offset = 0xcbf29ce484222325`, `prime = 0x100000001b3`) idéntica en WebAssembly y LLVM Nativo.
- Almacenamiento indexado con preservación estricta del **orden de inserción**:
  - `.keys() -> Vec<K>` y `.values() -> Vec<V>` retornan los elementos vivos en orden exacto de primera inserción (actualizar una clave existente mantiene su posición original).
  - La salida de `.keys()` y `.values()` es bit-a-bit idéntica entre WebAssembly/WASI y LLVM Nativo en todos los niveles de optimización.

### 2.3 API de `HashMap<K, V>`
- `HashMap::<K, V>::new() -> HashMap<K, V>` (y `HashMap::new()` cuando el tipo esperado es `HashMap<K, V>`).
- `m.insert(key: K, value: V) -> Unit` — requiere `m` mutable (`E0401` si inmutable, `E0403` si prestado); mueve `value` (y `key` si no es `Copy`, `E0402`).
- `m.get(key: K) -> Option<V>` — préstamo inmutable de `m` y de `key` (no mueve la clave); retorna copia del valor o `None`.
- `m.contains_key(key: K) -> Bool` — préstamo inmutable de `m` y de `key`.
- `m.remove(key: K) -> Option<V>` — requiere `m` mutable (`E0401`/`E0403`); préstamo inmutable de `key`; elimina la entrada y retorna `Some(valor)` o `None`.
- `m.len() -> Int64` — número de entradas vivas.
- `m.is_empty() -> Bool` — `m.len() == 0`.
- `m.keys() -> Vec<K>` — vector de claves vivas en orden de inserción.
- `m.values() -> Vec<V>` — vector de valores vivos en orden de inserción.

### 2.4 Ownership y Borrowing (`VELO-SPEC-008`)
- `HashMap<K, V>` es un tipo **Move** (no `Copy`); reutilizarlo tras moverlo emite **`E0402`**.
- Soporta préstamos `&HashMap<K, V>` (lectura) y `&mut HashMap<K, V>` (lectura/escritura) bajo verificación NLL (`E0403`/`E0404`).

## 3. Primitivas Deterministas de `String`

Todos los métodos prestan sus operandos sin moverlos (`&String`), operan de forma determinista y no usan punto flotante:
- `s.trim() -> String`: elimina espacios ASCII (`' '`, `'\t'`, `'\r'`, `'\n'`) al inicio y final.
- `s.starts_with(prefix: String) -> Bool`: verifica prefijo exacto de bytes UTF-8.
- `s.ends_with(suffix: String) -> Bool`: verifica sufijo exacto de bytes UTF-8.
- `s.to_upper() -> String`: convierte bytes ASCII `'a'..'z'` a `'A'..'Z'`.
- `s.to_lower() -> String`: convierte bytes ASCII `'A'..'Z'` a `'a'..'z'`.
- `s.split(sep: String) -> Vec<String>`: divide por coincidencia exacta de `sep` (si `sep` está vacío, retorna `[s]`).

## 4. Parsing Explícito Seguro (`Result<T, Error>`)

Cero conversiones implícitas; todo fallo retorna `Err(Error)` con código `AbiStatus` estable:
- `Decimal::parse(s: String) -> Result<Decimal, Error>`:
  - Acepta estrictamente `^[+-]?[0-9]+(\.[0-9]+)?$` sin espacios implícitos, preservando la escala exacta (p. ej. `"0.10"` → `Decimal(10, scale=2)`).
  - Entrada malformada → `Err` con `AbiStatus::InvalidFormat (5)`.
  - Desbordamiento (`> 38` dígitos significativos o `scale > 38`) → `Err` con `AbiStatus::Overflow (1)`.
- `Int64::parse(s: String) -> Result<Int64, Error>`:
  - Acepta estrictamente `^[+-]?[0-9]+$` en el rango exacto `[-9223372036854775808, 9223372036854775807]`.
  - Entrada malformada → `Err` con `AbiStatus::InvalidFormat (5)`.
  - Desbordamiento de 64 bits con signo → `Err` con `AbiStatus::Overflow (1)`.

## 5. Módulo Estándar `std::text` (`standard_library/core/text.velo`)

Escrito en VELO puro e importable mediante `import std::text { ... }`:
- `pub fn parse_decimal(input: String) -> Result<Decimal, Error>` (`input.trim()` + `Decimal::parse`)
- `pub fn parse_i64(input: String) -> Result<Int64, Error>` (`input.trim()` + `Int64::parse`)
- `pub fn is_blank(s: String) -> Bool`
- `pub fn normalize_code(s: String) -> String`
- `pub fn join(parts: &[String], sep: String) -> String`
- `pub fn split_csv_line(line: String) -> Vec<String>` (comillas RFC 4180: un campo que empieza por `"` conserva comas y espacios, y `""` es una comilla; los demás campos se recortan)
- `pub fn parse_decimal_csv(line: String) -> Result<Vec<Decimal>, Error>`
- `index_of(text, needle) -> Option<Int64>` y `substring(text, start, end) -> Option<String>`: posiciones en bytes, como `.len()`; `substring` devuelve `None` si el rango no es válido o corta un carácter.
- `replace(text, from, to)`, `repeat(text, times)` y `char_count(text)` (caracteres, no bytes).
- `pad_left(text, width, fill)` y `pad_right(text, width, fill)`: ancho en caracteres; no recortan.
- `format_thousands(x)` (`1,234.50`) y `format_number(x, group, point)` (`format_number(x, ".", ",")` da `1.234,50`).

## 6. Primitivas Aditivas `VELO_ABI_V0_3` (`runtime/ffi`)

- Mapa: `velo_abi_v0_3_map_new`, `velo_abi_v0_3_map_len`, `velo_abi_v0_3_map_insert`, `velo_abi_v0_3_map_get_ptr`, `velo_abi_v0_3_map_contains`, `velo_abi_v0_3_map_remove_ptr`, `velo_abi_v0_3_map_keys`, `velo_abi_v0_3_map_values`.
- Texto y Parsing: `velo_abi_v0_3_str_trim`, `velo_abi_v0_3_str_starts_with`, `velo_abi_v0_3_str_ends_with`, `velo_abi_v0_3_str_to_upper`, `velo_abi_v0_3_str_to_lower`, `velo_abi_v0_3_str_split`, `velo_abi_v0_3_dec_parse`, `velo_abi_v0_3_i64_parse`.
