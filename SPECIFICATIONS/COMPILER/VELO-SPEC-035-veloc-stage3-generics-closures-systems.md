# VELO-SPEC-035: Compilador *Self-Hosting* `veloc` Etapa 3 (Parte 1: Generics & Traits Monomorfizados, Closures & Combinadores, `Box<T>` y Perfil `VELO SYSTEMS` en VELO Puro)

- **ID:** `VELO-SPEC-035`
- **Versión:** `0.7.0-dev`
- **Estado:** `VERIFIED`
- **Dependencias:** `VELO-ADR-007`, `VELO-SPEC-015`, `VELO-SPEC-016`, `VELO-SPEC-021`, `VELO-SPEC-023`, `VELO-SPEC-031`, `VELO-SPEC-032`, `VELO-SPEC-033`, `VELO-SPEC-034`

## 1. Propósito

Evolucionar el compilador *self-hosting* **`veloc`** (100% VELO puro en `veloc/src/`) a la **Etapa 3 (Parte 1)** para eliminar las fronteras `E0701` sobre:
1. **Generics monomorfizados, `trait`, `impl Trait for Type` y *trait bounds*** (`VELO-SPEC-015`).
2. **Funciones de primera clase (`fn(P...) -> R`), *closures* con captura de entorno (`|x| ...`, `|| ...`) y combinadores funcionales** (`.map`, `.filter`, `.fold`, `VELO-SPEC-016`).
3. **Heap controlado (`Box<T>`) con ADTs recursivos** (`VELO-SPEC-021`).
4. **Perfil `VELO SYSTEMS`** (`--profile systems`, bloques `unsafe { ... }`, punteros crudos `*const T` / `*mut T`, allocator `Arena` determinista y primitivas criptográficas `std::crypto::{zeroize, ct_eq, ct_select_u8, ct_select_i16, ct_select_u32, random_bytes}`, `VELO-SPEC-023`).

La frontera explícita `E0701` permanece reservada únicamente para FFI nativo `extern "C"` y concurrencia estructurada `TaskGroup` (planificados para etapas posteriores).

## 2. Arquitectura Modular en `veloc/src/`

```text
veloc/src/
├── parser.velo           # Soporte completo de turbofish en patrones match / métodos y firmas trait
├── generics.velo         # [M32] Utilidades puras VELO de parseo, sustitución, mangling y unificación genérica
├── checker.velo          # Validación de traits (E0320–E0325), closures (E0312/E0501), perfiles (E0502/E0503), Box/Arena/Ptr
├── ir.velo               # Monomorfización determinista, captura de closures, combinadores, Box<T>, Arena y *const/*mut T
├── wasm_bin.velo         # Secciones WASM 4 (Table funcref) & 9 (Element) + opcode `call_indirect` (0x11)
├── codegen_rt_sys.velo   # [M32] Runtime WASM para Arena y primitivas `zeroize`/`ct_eq`/`ct_select`
├── codegen_rt_wasi.velo  # [M32] Soporte modular WASI `random_get` bajo `--allow-random`
├── codegen_wasm.velo     # Emisión WASM de `call_indirect`, `Box<T>`, `*const T`/`*mut T`, `Arena` y `std::crypto`
└── main.velo             # Flags CLI `--profile <easy|pro|systems>` en `check`, `emit-ir` y `build`
```

## 3. Contratos Técnicos

### 3.1 Generics Monomorfizados y Traits (`VELO-SPEC-015`)
- **Validación estática (`checker.velo`):**
  - Registro de `trait`, `impl Trait for Type` (incluyendo tipos núcleo como `Decimal`, `Int64`, `String` y bloques condicionales `impl<T: Bound> Trait for Wrapper<T>`).
  - Diagnósticos exactos: `E0320` (método requerido faltante), `E0321` (método extra o firma/receptor/efectos incompatibles), `E0322` (implementación duplicada), `E0323` (*trait bound* incumplido), `E0324` (imposibilidad de inferir argumento de tipo) y `E0325` (profundidad de monomorfización `> 32`).
- **Monomorfización en IR (`ir.velo`):**
  - Instanciación determinista bajo demanda de `struct<T...>`, `enum<T...>`, `fn<T...>` e `impl<T...>`, tanto explícita (*turbofish* `::<T>`) como inferida desde argumentos, campos o tipo esperado (`Self`, `Pair<A, B>::new`, `Either<L, R>`).
  - Despacho estático directo para `impl Trait for Type` sin tablas virtuales.

### 3.2 Funciones de Primera Clase, Closures y Combinadores (`VELO-SPEC-016`)
- **Representación uniforme (`IR_TY_FN`):** entero empaquetado de 64 bits `((table_slot << 32) | env_ptr)` en WebAssembly, manteniendo la ABI `(env_ptr: i32, params...) -> ret` para `call_indirect` sobre la tabla `funcref` 0 (Secciones 4 y 9 de WebAssembly 1.0).
- **Captura y pureza:** captura por valor en struct sintético de entorno en memoria lineal; prohíbe capturar referencias (`E0312`) y ejecutar efectos no declarados dentro de closures (`E0501`).
- **Funciones nombradas como valores:** síntesis automática de trampolines `(env_ptr, args...) -> ret` al pasar una `fn` nombrada como valor `fn(...) -> ...`.
- **Combinadores:** `.map(f)`, `.filter(pred)` y `.fold(init, f)` sobre `Vec<T>`, `&[T]` y `&mut [T]` con inferencia automática de parámetros y tipos de retorno de closures.

### 3.3 `Box<T>` y Perfil `VELO SYSTEMS` (`VELO-SPEC-021`, `VELO-SPEC-023`)
- **`Box<T>` (`IR_TY_BOX`):** `Box::new(val)`, `.as_ref()`, `.as_mut()`, `.set(val)`, `.into_inner()`, `*b`, `.as_ptr()`, `.as_mut_ptr()`, con soporte para `enum` y `struct` recursivos (`Box<Expr>`, `Option<Box<Node>>`).
- **Perfiles y `unsafe`:** flag `--profile <easy|pro|systems>` en `veloc check`, `emit-ir` y `build` (por defecto `easy`). `sys.unsafe` fuera de `--profile systems` emite `E0502`; operaciones `unsafe` de punteros crudos (`.read()`, `.write()`, `.offset()`, `.add()`, `.sub()`) fuera de `unsafe { ... }` emiten `E0503`; `.write()` sobre `*const T` o `.as_mut_ptr()` sobre inmutable emiten `E0401`.
- **`Arena` y `std::crypto`:** `Arena::new`, `.capacity()`, `.used()`, `.remaining()`, `.alloc_bytes(size, align)`, `.alloc_raw(size, align)`, `.reset()`, `.reset_zeroize()`, más `std::crypto::{zeroize, ct_eq, ct_select_u8, ct_select_i16, ct_select_u32, random_bytes}` con paridad WASM frente a Stage 0.

## 4. Criterios de Aceptación (`AT-39a..d`)

- `AT-39a` (**Higiene, `--profile` y Bootstrap *Fixed-Point***): `velo fmt --check veloc/src`, pruebas puras en `veloc/src/` y autocompilación de punto fijo **`veloc2.wasm == veloc3.wasm`** bajo Wasmtime pasan tras integrar Etapa 3.
- `AT-39b` (**Generics, Traits, Closures, Combinadores y `Box<T>`**): `veloc build` compila y ejecuta en Wasmtime con paridad bit-a-bit frente a Stage 0 (`velo run`) los programas insignia [`examples/generics_and_traits.velo`](../../examples/generics_and_traits.velo), [`examples/closures_and_slices.velo`](../../examples/closures_and_slices.velo) y [`examples/box_slices_and_hashset.velo`](../../examples/box_slices_and_hashset.velo), además de funciones de orden superior y closures anidados/capturantes.
- `AT-39c` (**`VELO SYSTEMS` + `Arena` + Punteros Crudos + `std::crypto`**): `veloc build --profile systems` compila y ejecuta con paridad bit-a-bit frente a Stage 0 [`examples/systems_arena_and_crypto.velo`](../../examples/systems_arena_and_crypto.velo), y rechaza correctamente diagnósticos negativos (`E0320`–`E0325`, `E0501`, `E0502`, `E0503`, `E0401`, `E0312`) más la frontera restante `E0701` (`extern "C"`).
- `AT-39d` (**Documentación Bilingüe y Privacidad**): `VELO-SPEC-035` en `VERIFIED`, `SPECIFICATIONS/REGISTRY.md`, `README.{md,es.md}`, `docs/{GETTING_STARTED,LANGUAGE_TOUR}.{md,es.md}`, `CHANGELOG.{md,es.md}` actualizados y cero apariciones de referencias personales.
