# VELO-SPEC-039: Motor `Decimal` Nativo en Línea (Caminos Rápidos, `div_round`, Especialización por Escala) y Binarios Nativos Compactos

- **ID:** `VELO-SPEC-039`
- **Versión:** `0.8.0-dev`
- **Estado:** `TESTED`
- **Dependencias:** `VELO-SPEC-002` (motor de precisión), `VELO-SPEC-005` (VELO IR), `VELO-ADR-002` (backend LLVM), `VELO-SPEC-037`

## 1. Propósito

Acercar el rendimiento nativo de VELO al de C y Rust **sin renunciar a la aritmética decimal exacta**. En `v0.7.0` cada `+`, `-`, `*` y comparación de `Decimal` del backend LLVM era una llamada opaca a `libvelo_rt_ffi.a` (conversión a `Decimal`, validación, operación y conversión de vuelta). Con 50,000 operaciones el arranque del proceso ocultaba ese coste; con 5,000,000 operaciones VELO tardaba `187 ms`.

## 2. Diseño

### 2.1 Caminos rápidos en línea (`compiler/codegen/src/llvm.rs`, `DEC_FAST_PATHS_LL`)

Funciones internas `alwaysinline` `@velo_dec_{add,sub,mul,cmp}_fast` sobre el `%VeloDec = {lo, hi, scale, neg}` de la ABI:

- **Suma/resta/comparación:** si `hi == 0` en ambos operandos, `scale ≤ 38` y la diferencia de escalas es `≤ 18`, se alinean las magnitudes con un producto `64×64 → 128` por `10^d` y se opera en `i128`. Las magnitudes quedan `< 1.9·10^37`, así que la suma nunca supera `MAX_MANTISSA` (`10^38 − 1`). Si ambos operandos son no negativos se usa una suma sin signo directa.
- **Multiplicación:** si ambas magnitudes son `< 2^63` y `scale_a + scale_b ≤ 38`, el producto (`< 2^126 < 10^38`) se calcula en `i128`.
- **`div_round(b, s, modo)`:** replica la rama rápida de `checked_div_round`. Condiciones: `hi == 0` en ambos operandos, divisor distinto de cero, `0 ≤ s ≤ 38` y `|s + scale_b − scale_a| ≤ 18`. Numerador y denominador se escalan con `10^|shift|` (`< 2^124`, sin desbordamiento posible ni en el cociente ni en el `+1` del redondeo). La división es de 64 bits si ambos caben y de 128 bits si no. Los seis modos (`HALF_UP`, `HALF_EVEN`, `DOWN`, `UP`, `FLOOR`, `CEILING`; código desconocido equivale a `HALF_EVEN`) siguen `should_round_up_u128`. El resultado es `Ok` con escala `s` y signo `0` para el cero. División por cero y escala inválida van siempre al motor, que devuelve el `Err` correspondiente.
- **Resultado idéntico al motor:** misma magnitud, misma escala (`max` para suma y resta, suma de escalas en la multiplicación, sin normalizar) y signo `0` para el cero, como en `Decimal::into_sign_magnitude`.
- **Fuera del camino rápido:** se llama al motor exacto (`velo_abi_v0_1_dec_*`) mediante funciones `noinline cold` que reciben y devuelven `%VeloDec` por valor. Así las ranuras `alloca` del llamador no escapan y LLVM (`SROA`/`mem2reg`) las mantiene en registros; además no quedan `alloca` dinámicas dentro de los bucles.

### 2.2 Especialización por escala

`dec_scale_hints` infiere, por función y hasta un punto fijo, la escala estática de cada valor `Decimal`:

- **Constantes:** su escala.
- **`+` / `-`:** la escala máxima de los operandos.
- **`*`:** la suma de escalas, si es `≤ 38`.
- **Negación:** la escala del operando.
- **Locales:** una local tiene escala conocida si todas sus asignaciones coinciden; las locales prestadas (`&`, `&mut`) quedan excluidas.

Cuando ambos operandos tienen escala conocida se emite `@velo_dec_{op}_k{SA}_{SB}`, con factores de escala constantes y escala de resultado constante. Esa variante comprueba `hi == 0`, operandos no negativos y escalas de ejecución iguales a las inferidas; si alguna comprobación falla, recurre al camino general. **La pista nunca afecta a la exactitud, solo a la velocidad.**

### 2.3 Binarios compactos (`compiler/driver/src/lib.rs`)

El enlazado nativo añade `-Wl,-dead_strip` (macOS) o `-Wl,--gc-sections` (Linux).

## 3. Resultados (`benchmarks/RESULTS.md`, 11 ejecuciones, `arm64 / macOS`)

| Medición | `v0.7.0` | `v0.8.0-dev` | C | Rust |
|---|---:|---:|---:|---:|
| Benchmark 2b, 5M tx (nativo) | `187 ms` | `16.49 ms` | `3.59 ms`¹ | `7.98 ms` |
| Benchmark 3b, 2M cuotas (nativo) | `62.8 ms`² | `15.22 ms` | `11.21 ms` | `12.39 ms` |
| Benchmark 2, 50k tx (nativo)³ | `8.34 ms` | `5.32 ms` | `7.29 ms` | `6.41 ms` |
| Benchmark 3, 20k cuotas (nativo)³ | `6.50 ms` | `6.05 ms` | `3.69 ms` | `3.96 ms` |
| Binario nativo mínimo | `1,569,448 B` | `469,080 B` | `33,432 B` | — |
| `veloc` nativo | `2,339,040 B` | `1,257,088 B` | — | — |

¹ `clang -O3` reduce casi por completo el bucle de escala fija conocida en compilación; su tiempo es casi solo el arranque del proceso.
² Medido en este equipo con el compilador previo a este cambio, con el mismo método.
³ Filas dentro del ruido del arranque del proceso (máximos de hasta ~15 ms en todas las implementaciones); la comparación fiable son las filas escaladas.

## 4. Pendiente

- **Escala estática a través de llamadas y campos de estructuras:** la inferencia actual es intraprocedural y solo cubre locales y valores SSA.
- **Referencias C/Rust para la suite poscuántica (Benchmark 4).**

## 5. Criterios de Aceptación (`AT-43a..c`)

- `AT-43a` (**Exactitud**): programas de casos límite producen salida idéntica en nativo y en WASM (que no usa estos caminos):
  - negativos y ceros con signo;
  - diferencias de escala `> 18`;
  - resultados `> 2^64`;
  - productos cerca de `10^38`;
  - desbordamiento que provoca *trap* en ambos;
  - comparaciones;
  - pistas de escala incumplidas en ejecución;
  - `div_round` con los 6 modos, 3 escalas objetivo, desplazamientos de escala positivos y negativos, magnitudes de hasta `2^64`, división por cero y escala `39` (308 casos).
- `AT-43b` (**Sin regresión**): la suite completa del workspace pasa, y también el punto fijo `veloc2.wasm == veloc3.wasm == salida de veloc nativo`.
- `AT-43c` (**Benchmarks**): `run_benchmarks.py` verifica la salida exacta de cada fila, incluidas las nuevas referencias C/Rust y los Benchmarks 2b/3b.
