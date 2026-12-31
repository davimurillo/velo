# VELO-SPEC-039: Motor `Decimal` Nativo en Línea (Caminos Rápidos, `div_round`, Especialización por Escala), Binarios Nativos Compactos y Runtime sin Pánicos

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
- **`div_round(b, s, modo)` y `round(s, modo)` con `s` constante (`0..=38`):** escala `s`; `unwrap` la propaga.
- **Locales:** una local tiene escala conocida si todas sus asignaciones coinciden; las locales prestadas (`&`, `&mut`) quedan excluidas.

Cuando ambos operandos tienen escala conocida se emite `@velo_dec_{op}_k{SA}_{SB}`, con factores de escala constantes y escala de resultado constante. Para `div_round` se emite `@velo_dec_div_round_k{SA}_{SB}_{TS}` si además la escala objetivo es constante y el desplazamiento `TS + SB − SA` está en `[-18, 18]`:
- comprueba `hi == 0`, divisor distinto de cero y escalas de ejecución `SA`/`SB`;
- escala numerador y denominador con factores constantes y comparte la cola de redondeo de `@velo_dec_div_round_fast`;
- con un divisor constante, LLVM convierte la división en multiplicaciones por el inverso;
- cualquier otro caso llama al camino general. Esa variante comprueba `hi == 0`, operandos no negativos y escalas de ejecución iguales a las inferidas; si alguna comprobación falla, recurre al camino general. **La pista nunca afecta a la exactitud, solo a la velocidad.**

### 2.3 Binarios compactos (`compiler/driver/src/lib.rs`)

El enlazado nativo añade `-Wl,-dead_strip` (macOS) o `-Wl,--gc-sections` (Linux).

### 2.4 Runtime nativo sin pánicos (arranque al nivel de C)

Un programa VELO nativo con `main` vacío ya arrancaba como C, pero cualquier `print` o operación `Decimal` añadía `~430 KB` y `~0.25 ms` de arranque. La causa era la maquinaria de pánico y *backtrace* precompilada de `std` (`gimli`, `addr2line`, `rustc_demangle`, `std::io`), que `-dead_strip` no puede eliminar si un solo camino alcanzable puede entrar en pánico. Se cierran todos esos caminos:

- **Salida (`runtime/ffi`):** `print` de `Str`, `Int64`, `UInt64`, `Bool` y `Decimal` formatea en un búfer de pila y escribe la línea completa con `write(2)` sobre el descriptor 1, reintentando escrituras parciales y `EINTR`. Antes se usaba `println!`/`io::stdout()`, que hace *line buffering*: escribir cada línea al momento conserva el mismo orden entre `stdout` y `stderr`, también en tuberías. El formato de `Decimal` replica exactamente `impl Display for Decimal`. Fuera de Unix se mantiene `std::io`.
- **Trap (`velo_abi_v0_1_trap` y `trap_status`):** escribe `VELO runtime error: status N` en el descriptor 2 y llama a `exit` de libc. El mensaje y el código de salida no cambian.
- **`panic = "abort"`** en los perfiles `dev` y `release` del workspace. Así las funciones `extern "C"` no llevan la guarda `panic_cannot_unwind`. Ningún crate usa `catch_unwind` ni hilos, y Cargo sigue compilando los tests con `unwind`.
- **Motor `Decimal` (`runtime/decimal`):** las tablas `POW10_U128[...]` se indexan con `pow10(n) -> Result`, o con un índice acotado a `MAX_PRECISION` en `cmp_exact`. La rama rápida de `checked_div_round` usa `checked_div`/`checked_rem`. Para valores `Decimal` válidos los resultados son idénticos.
- **Divisiones de 128 bits (macOS, `compiler/driver`):** el enlazado pasa `-lSystem` antes del archivo del runtime. Así `___divti3`/`___udivti3` se resuelven en compiler-rt de libSystem y no en `compiler_builtins` de Rust, cuya comprobación de división por cero alcanza el *panic handler* de `std`.

Resultado: `hello world`, el bucle entero y los benchmarks `Decimal` pasan de `~470 KB` a `~34–35 KB`, como C (`33,432 B`). Su arranque queda dentro del ruido de C.

### 2.5 `Decimal` desempaquetado con desoptimización

Aun especializadas, las operaciones sobre `%VeloDec` llevan en cada paso comprobaciones de `hi`, signo y escala. Además, su camino lento puede devolver otra escala. Eso impide a LLVM tratar el bucle como aritmética entera (variables de inducción, *strength reduction*, desenrollado). Por eso el backend versiona la función:

- **Plan (`unbox_plan`).** Se desempaquetan:
  - los valores `Decimal` con escala inferida producidos por constantes, `+`, `-`, `*`, negación o lecturas de locales desempaquetadas;
  - las locales `Decimal` nunca prestadas ni asignadas por campo, cuyas asignaciones guardan siempre valores desempaquetados **de una misma escala**.

  El plan exige al menos una operación aritmética, y no se aplica a funciones `extern` ni a funciones con más de 4,000 instrucciones.
- **Copia especializada (`bb*`, la que se ejecuta primero).** Esos valores viven como mantisas `i128` con signo en su escala estática:
  - `+` y `-` alinean con factores constantes;
  - `*` exige magnitudes `< 2^63`;
  - el resultado y cada operando alineado deben cumplir `|m| ≤ 10^38 − 1`. Esos son justo los casos en que el motor no normaliza ni falla, así que el resultado coincide con el del motor.

  Cualquier otra instrucción consume valores empaquetados: antes de ella se empaqueta `%VeloDec` a partir de la mantisa, solo para los valores que menciona. Lo mismo vale para `return`.
- **Desoptimización.** Si una comprobación falla, se guarda el punto de fallo y se salta al bloque compartido `deopt`. Este empaqueta todos los valores y locales desempaquetados en sus ranuras habituales y continúa en la **copia genérica** (`gbb*`, el código de siempre) justo antes de la operación que falló. Esa operación se vuelve a ejecutar con el motor exacto: normaliza, desborda y hace *trap* igual que antes. La ejecución ya no vuelve a la copia especializada.

**Paridad del motor nativo con WASM (suma y resta).** Se detectó al verificar el desempaquetado: si alinear un operando a la escala mayor superaba los 38 dígitos, `checked_add` de `runtime/decimal` normalizaba **ambos** operandos antes de sumar. El resultado podía perder escala sin necesidad (`10^35` en escala 2 más `1.000` daba `…001` en nativo y `…001.00` en WASM). Ahora se alinea en `i128` sin normalizar y, si no cabe, la ruta exacta en 512 bits suma y solo recorta ceros finales **del resultado**, igual que `dec_add_sub` del runtime WASM. La comprobación con 203 programas aleatorios da salida idéntica en nativo y WASM, y hay un test de regresión en `velo-rt-decimal`.

Verificación:
- 600 programas aleatorios mezclan escalas, negativos, magnitudes hasta `10^37` y por encima de `2^63`, bucles, comparaciones e impresiones. En 360 se desempaqueta alguna función y 189 terminan en *trap*.
- Esos 600, los 21 ejemplos y los programas de casos límite producen salida y código de salida idénticos al compilador anterior.

### 2.6 Acceso a `Vec` y slices en línea

El perfil de la suite poscuántica (Benchmark 4) mostró que la mayor parte del tiempo no estaba en Keccak ni en la NTT, sino en llamadas al runtime por **cada acceso a un elemento**: `velo_abi_v0_3_slice_elem_ptr`, `velo_abi_v0_2_vec_elem_ptr`, `velo_abi_v0_2_vec_push` y `velo_abi_v0_2_vec_len`. Ahora el backend emite en cada módulo versiones `internal alwaysinline` (`VEC_INLINE_LL`) con la misma semántica:

- **Límites:** comparación sin signo `idx < len`, que rechaza también índices negativos, y `velo_abi_v0_1_trap(9)` (`IndexOutOfBounds`) si falla, el mismo estado que antes.
- **`push`:** el camino con capacidad libre copia el elemento con `llvm.memcpy` y sube `len`; solo el crecimiento llama al runtime.
- `velo_abi_v0_4_crypto_ct_select_u64` **no** se pone en línea: depende de `black_box` para seguir siendo de tiempo constante.

Al quedar en línea, LLVM elimina comprobaciones redundantes dentro de los bucles y vectoriza. La suite poscuántica nativa pasa de `8.91 ms` a `5.60 ms` (OpenSSL `5.38 ms`, medición intercalada de 31 ejecuciones), con el mismo checksum.

## 3. Resultados (`benchmarks/RESULTS.md`, 11 ejecuciones intercaladas por rondas, `arm64 / macOS`)

| Medición | `v0.7.0` | `v0.8.0-dev` | C | Rust |
|---|---:|---:|---:|---:|
| Benchmark 2b, 5M tx (nativo) | `187 ms` | `7.71 ms`⁷ | `3.50 ms`¹ | `6.06 ms` |
| Benchmark 3b, 2M cuotas (nativo) | `62.8 ms`² | `7.75 ms`⁶ | `8.62 ms` | `10.75 ms` |
| Benchmark 2, 50k tx (nativo)³ | `8.34 ms` | `2.90 ms` | `3.81 ms` | `3.22 ms` |
| Benchmark 3, 20k cuotas (nativo)³ | `6.50 ms` | `2.96 ms` | `3.68 ms` | `3.46 ms` |
| Benchmark 4, suite poscuántica (nativo) | — | `5.94 ms`⁸ | `6.28 ms`⁵ | — |
| Binario nativo mínimo | `1,569,448 B` | `33,656 B`⁴ | `33,432 B` | — |
| Binario nativo de los benchmarks `Decimal` | `~1.57 MB` | `34,808–35,024 B`⁴ | — | — |
| Arranque de `hello world` nativo (mediana, 200 ejecuciones) | — | igual que C⁴ (antes `+~0.25 ms`) | `~2.2–2.5 ms` | — |
| `veloc` nativo | `2,339,040 B` | `1,232,944 B` | — | — |

¹ `clang -O3` reduce casi por completo el bucle de escala fija conocida en compilación; su tiempo es casi solo el arranque del proceso.
² Medido en este equipo con el compilador previo a este cambio, con el mismo método.
³ En estas filas domina el arranque del proceso (~3 ms); la comparación fiable son las filas escaladas.
⁵ OpenSSL 3.6.2 (`libcrypto` estática, rutinas en ensamblador), mismo checksum que VELO; incluye la carga de *providers*.
⁴ Con el runtime sin pánicos (§2.4); con solo `-dead_strip` eran `469,080 B`.
⁷ Con el desempaquetado (§2.5); antes `15.76 ms`. Medición aislada (31 ejecuciones): `15.06 ms` → `7.1 ms`, Rust `5.7 ms`.
⁸ Con el acceso en línea (§2.6); antes `9.00 ms`. Las dos filas están dentro del ruido entre sí: en la medición aislada VELO tarda `5.60 ms` y OpenSSL `5.38 ms`.
⁶ Con la especialización de `div_round` (§2.2) y el desempaquetado de `total`/`amount` (§2.5); antes `14.93 ms`. Medición aislada (31 ejecuciones): `12.3 ms` → `8.9 ms`, Rust `10.2 ms`.

## 4. Pendiente

- **Escala estática a través de llamadas y campos de estructuras:** la inferencia actual es intraprocedural y solo cubre locales y valores SSA.
- **Referencia Rust para la suite poscuántica (Benchmark 4)** (la de C ya existe, con OpenSSL).
- **Runtime sin pánicos en Linux:** `write(2)`, `exit` y `panic = "abort"` también aplican, pero las divisiones de 128 bits siguen viniendo de `compiler_builtins`; falta medirlo en un equipo Linux.

## 5. Criterios de Aceptación (`AT-43a..g`)

- `AT-43a` (**Exactitud**): programas de casos límite producen salida idéntica en nativo y en WASM (que no usa estos caminos):
  - negativos y ceros con signo;
  - diferencias de escala `> 18`;
  - resultados `> 2^64`;
  - productos cerca de `10^38`;
  - desbordamiento que provoca *trap* en ambos;
  - comparaciones;
  - pistas de escala incumplidas en ejecución;
  - `div_round` con los 6 modos, 3 escalas objetivo, desplazamientos de escala positivos y negativos, magnitudes de hasta `2^64`, división por cero y escala `39` (308 casos; 277 usan la variante `div_round_k` especializada).
- `AT-43b` (**Sin regresión**): la suite completa del workspace pasa, y también el punto fijo `veloc2.wasm == veloc3.wasm == salida de veloc nativo`.
- `AT-43d` (**Runtime sin pánicos**): en macOS, un binario nativo que imprime `Str`/`Int64`/`Decimal` y usa `+`, `*`, comparaciones y `div_round` no contiene símbolos `backtrace` y pesa `< 64 KB`. Un programa que desborda imprime en `stderr` el mismo `VELO runtime error: status N` y sale con el mismo código que en WASM, respetando el orden con `stdout` en una tubería. Los 21 ejemplos de `examples/` producen salida y código de salida idénticos en nativo y en WASM.
- `AT-43e` (**Referencia poscuántica en C**): `benchmarks/pqc_suite/bench_openssl.c` ejecuta con OpenSSL `>= 3.5` (`libcrypto` estática) la misma suite que `bench.velo`. Hace `ML-KEM-768` con semilla `d||z` y encapsulado con `m` fijo, el sobre `VPQ\x01` (`SHAKE256` → clave y nonce de `ChaCha20-Poly1305`, AAD ligada) y `ML-DSA-65` determinista con contexto, y produce el mismo checksum SHA3-256 que VELO. `run_benchmarks.py` la omite con un aviso si no encuentra OpenSSL `>= 3.5`.
- `AT-43f` (**Desempaquetado**): 600 programas aleatorios (mezcla de escalas, negativos, magnitudes que fuerzan la desoptimización, *traps*), los ejemplos y los programas de casos límite producen salida y código de salida idénticos con y sin desempaquetado.
- `AT-43g` (**Acceso en línea**): índices fuera de rango y negativos en `Vec` y en slices terminan con `status 9` igual que en WASM. Los ejemplos, los benchmarks y 150 programas aleatorios producen salida y código de salida idénticos a los del compilador anterior.
- `AT-43c` (**Benchmarks**): `run_benchmarks.py` verifica la salida exacta de cada fila, incluidas las nuevas referencias C/Rust y los Benchmarks 2b/3b.
