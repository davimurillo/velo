# VELO-SPEC-043: `.to_string()`, `std::math` Ampliado y `std::random`

- **ID:** `VELO-SPEC-043`
- **Versión:** `0.9.0`
- **Estado:** `TESTED`
- **Dependencias:** `VELO-SPEC-004` (motor de precisión), `VELO-SPEC-012` (`std`), `VELO-SPEC-015` (generics), `VELO-SPEC-022` (CSPRNG)

## 1. `.to_string()`

`n.to_string()` devuelve exactamente el texto que escribiría `print(n)`, sin el salto de línea. Existe para los 8 tipos enteros, `Bool` y `Decimal` (conserva los ceros finales: `1.50` da `"1.50"`), también a través de `&T` y dentro de funciones genéricas. `print` y `.to_string()` comparten el mismo código de formato en cada backend.

`std::testing::format_i64` y `format_u64` se conservan y delegan en `.to_string()`.

## 2. `std::math`

| Función | Resultado |
|---|---|
| `sign(x)` | `-1`, `0` o `1`, para cualquier tipo numérico |
| `floor(x)`, `ceil(x)`, `trunc(x)` | `Decimal` sin decimales |
| `pow(base, exp)` | Potencia exacta; *trap* `Overflow` si no cabe |
| `pow_rounded(base, exp, scale, mode)` | Redondea en cada multiplicación, como una contabilidad por períodos |
| `pow_i64(base, exp)` | Potencia entera exacta |
| `sqrt(x, scale, mode)` | Raíz cuadrada con redondeo correcto, `scale` de `0` a `30` |
| `gcd(a, b)`, `lcm(a, b)` | Nunca negativos |
| `sum(values)`, `average(values, scale, mode)` | Suma exacta y media redondeada |

Los exponentes negativos, las raíces de negativos y la media de una lista vacía devuelven `Err`.

## 3. `std::random`

- `Random::from_seed(seed)`: secuencia repetible (SplitMix64, la misma que `std::testing::Rng`). `Random::from_system()` toma la semilla del sistema y exige el efecto `crypto.random`.
- Métodos: `next_u64()`, `int(lo, hi)`, `bool()` y `decimal(lo, hi, scale)`. Los límites se incluyen y todos los valores son igual de probables: se descartan los valores que producirían sesgo.
- Funciones: `random_int(lo, hi)`, `shuffle(&mut rng, &mut items)` y `choice(&mut rng, items)`.

**No sirve para secretos.** Las claves y los tokens requieren `std::crypto::random_bytes`.

## 4. Inferencia de tipos

Stage 0 infiere ahora `T` en parámetros `&[T]` y `&mut [T]`, y a partir de `.as_slice()`. Antes exigía escribir `f::<Int64>(...)` (`E0324`).

## 5. Criterios de Aceptación

`tests/semantics/std_random_to_string_acceptance.rs`: 246 valores calculados con el módulo `decimal` de Python, uniformidad y permisos de `std::random`, y la misma salida en WASM, nativo y programas compilados con `veloc`.
