<p align="center">
  <img src="docs/assets/velo-logo.jpg" alt="Logo del Lenguaje de Programación VELO" width="280" />
</p>

# VELO — Lenguaje Versátil de Ingeniería y Operaciones (*Versatile Engineering Language & Operations*)

> 🌐 **Idioma / Language:** [English (`README.md`)](README.md) | **Español**
>
> **Estado:** `v0.6.0` Publicado (Hitos `M0–M29` `VERIFIED`) · **Licencia:** Dual `MIT OR Apache-2.0` ([`VELO-ADR-006`](SPECIFICATIONS/ADR/ADR-006-license-and-v0-2-abi.md))

**VELO** (*Versatile Engineering Language & Operations* — **Lenguaje Versátil de Ingeniería y Operaciones**) es un lenguaje de programación independiente, multipropósito, seguro en memoria y determinista con un **motor decimal financiero nativo de 128 bits en base 10** integrado directamente desde el compilador, su Representación Intermedia (`VELO IR`) y su runtime modular (`VELO_ABI_V0_4`).

### Significado y Propósito de VELO

- **V — Versatile (*Versátil*):** adaptable a múltiples plataformas, industrias y aplicaciones (verificado hoy mediante doble backend oficial **WebAssembly/WASI** y **LLVM Nativo**, perfiles progresivos `easy`/`pro`/`systems` e interoperabilidad con C/TypeScript/WASM; diseñado para escalar hacia entornos móviles, embebidos y *bare-metal*).
- **E — Engineering (*Ingeniería*):** precisión, rendimiento nativo, rigor arquitectónico y control explícito (`Decimal` exacto de 128 bits en base 10, cero conversiones implícitas, *ownership* y *borrowing* CFG+NLL sin GC obligatorio, efectos *Default Deny*, perfil `VELO SYSTEMS` con `unsafe`/punteros crudos/`Arena`, cero dependencias Rust de terceros en el compilador y especificaciones formales auditadas).
- **L — Language (*Lenguaje*):** un lenguaje de programación independiente, con sintaxis, gramática formal, compilador multipaso, `VELO IR`, runtime modular con ABI versionada (`VELO_ABI_V0_4`), biblioteca estándar en VELO puro (`14` módulos `std::*`), toolchain completo (`velo`, `velo lsp`, `velo test` v2, VPM) y compilador *self-hosting* en marcha (`veloc/` Etapa 1 escrito 100% en VELO).
- **O — Operations (*Operaciones*):** diseñado para operaciones críticas, automatización, sistemas empresariales, financieros, industriales y distribuidos (base verificada hoy: contabilidad y tipos monetarios exactos, concurrencia estructurada `fail_fast` con limpieza obligatoria, sandbox *Default Deny* por capacidades, criptografía poscuántica en VELO puro interoperable con OpenSSL 3.6.2 y pruebas reproducibles con mocks deterministas; los motores especializados de red, bases de datos, sistemas distribuidos y automatización industrial se construirán sobre este núcleo).

---

## Capacidades Verificadas (`v0.6.0`)

- **Motor Decimal Financiero Nativo (`#![no_std]`, cero `Float64`):**
  - Literales decimales exactos por defecto (`0.1 + 0.2 == 0.3` en compilación y ejecución).
  - `Decimal` (38 dígitos base-10), `Decimal<P, S>`, los 6 modos de redondeo (`HALF_UP`, `HALF_EVEN`, `DOWN`, `UP`, `FLOOR`, `CEILING`), división explícita (`div_exact`, `div_round` — el operador `/` directo está prohibido sobre decimales), detección estricta de overflow y tipos financieros semánticos (`Money<C>`, `Rate<From, To>`, `Percentage` y `DynamicMoney` con verificación de moneda en runtime).
- **Tipos de Dominio y Pattern Matching Exhaustivo (`M7`, `M8`):**
  - `struct` nominales, bloques `impl` (`Self`, funciones asociadas, `self`, `&self`, `&mut self`), tuplas tipadas (`.0`, `.0.1` encadenado) y semántica de valor plana inline sin aliasing oculto.
  - `enum` algebraicos (ADTs con variantes unitarias y con múltiples payloads), `Option<T>` de primera clase (`Some`, `None`, `.is_some()`, `.is_none()`, `.unwrap()` con trap `AbiStatus::UnwrapNone`, `.unwrap_or()`), `match` exhaustivo (`E0310` si faltan casos, `W0102` en brazos inalcanzables) e igualdad UTF-8 exacta (`==` / `!=`) sobre `String`.
- **Módulos Multi-Archivo, Biblioteca Estándar y VPM Reproducible (`M9`):**
  - Sintaxis explícita `import` (selectiva `import std::math { abs_dec }`, calificada `import billing::tax` y con alias `import std::finance as fin`).
  - Detección estática de módulos faltantes (`E0204`), ciclos de importación (`E0205`) y visibilidad estricta `pub` (`E0206`).
  - `standard_library/core` escrito en VELO puro (`14` módulos): [`std::math`](standard_library/core/math.velo), [`std::finance`](standard_library/core/finance.velo), [`std::text`](standard_library/core/text.velo), [`std::hash`](standard_library/core/hash.velo) (SHA-256 FIPS 180-4), [`std::sha3`](standard_library/core/sha3.velo) (SHA-3 y SHAKE FIPS 202), [`std::testing`](standard_library/core/testing.velo) (*property-based testing* con `Rng` SplitMix64 determinista y *shrinking* automático), [`std::fs`](standard_library/core/fs.velo), [`std::io`](standard_library/core/io.velo), [`std::env`](standard_library/core/env.velo), [`std::process`](standard_library/core/process.velo), [`std::crypto`](standard_library/core/crypto.velo), [`std::crypto::aead`](standard_library/core/aead.velo) (ChaCha20-Poly1305 RFC 8439), [`std::crypto::pqc`](standard_library/core/pqc.velo) (`ML-KEM-768` FIPS 203 + sobres sellados `VPQ\x01`) y [`std::crypto::pqc_dsa`](standard_library/core/pqc_dsa.velo) (firmas `ML-DSA-65` FIPS 204).
  - Manifiesto `velo.toml` con SemVer + dependencias locales por ruta (`path`) y lockfile determinista `velo.lock` verificado con SHA-256 FIPS 180-4 (`velo lock [--check]`).
- **Colecciones Seguras, Bucles `for`, `String` Dinámico y Núcleo de Memoria (`M10`):**
  - `Vec<T>` dinámico (`[a, b, c]`, `Vec::<T>::new()`, `.push()`, `.pop()`, `.get()`, `.len()`, `.is_empty()`) con indexación verificada `v[i]` / `v[i] = x` que detiene determinísticamente con `AbiStatus::IndexOutOfBounds (9)`, semántica Move (`E0402`), mutabilidad estricta (`E0401`) y prevención de invalidación de iteradores (`E0403`).
  - Bucles `for i in start..end` (rango semiabierto con `break`/`continue`) y `for item in col` sobre colecciones.
  - `String` dinámico (`+` sin mover operandos, `.len()`, `.is_empty()`, `.contains()`), `Percentage` exacto, `DynamicMoney` con validación de divisa (`AbiStatus::CurrencyMismatch (6)`) y núcleo `#![no_std]` sin `unsafe` `velo-rt-memory` (`BumpArena` + crecimiento geométrico).
- **Seguridad de Memoria y Efectos *Default Deny*:**
  - Inmutabilidad por defecto (`let` vs `let mut`), cero conversiones numéricas implícitas (`E0302`), evaluación estricta izquierda-a-derecha, manejo obligatorio de `Result<T, E>` (`W0101` + propagación `?` + descarte explícito `discard(...)`).
  - Verificador de **Ownership & Borrowing sobre CFG (NLL)** (`E0402–E0404`) sobre primitivos, structs, enums, vectores, campos y métodos.
  - Analizador transitivo de **Efectos *Default Deny*** (`E0501–E0502`) a través de funciones, métodos y módulos, con perfiles (`easy`, `pro`, `systems`).
- **Generics Monomorfizados, Traits y Trait Bounds (`M12`, `VELO-ADR-007`, `VELO-SPEC-015`):**
  - Monomorfización determinista sin overhead en tiempo de ejecución para `struct`, `enum`, `fn` y bloques `impl` genéricos con inferencia local de argumentos de tipo (`E0324`), *turbofish* explícito (`::<T>`) y límite de profundidad (`E0325`).
  - Declaraciones nominales `trait`, `impl Trait for Type` (incluyendo tipos núcleo como `Decimal` e implementaciones genéricas condicionales `impl<T: Valued> Valued for Boxed<T>`), desreferencia explícita `*expr` sobre referencias `Copy` y validación de contratos (`E0320`–`E0323`).
  - Preserva Ownership estructural Copy/Move (`E0402`), exhaustividad en `match` (`E0310`) y efectos *Default Deny* (`E0501`) en cada especialización.
- **Funciones de Primera Clase, Closures, Combinadores y Slices Seguros (`M13`, `VELO-SPEC-016`):**
  - Valores funcionales uniformes `fn(P1, ...) -> R` (funciones nombradas y *closures* con captura por valor `|x| ...` / `|| ...`, incluyendo *closures* anidados y retornados) compilados a tablas `funcref` WASM 1.0 (`call_indirect`) y `{ ptr, ptr }` LLVM (`%VeloFn`) con `VELO_ABI_V0_3`.
  - Combinadores funcionales (`.filter()`, `.map()`, `.fold()`) sobre `Vec<T>` y `&[T]` con evaluación izquierda-a-derecha, Ownership Move (`E0402`), prohibición de capturar referencias/slices (`E0312`) y pureza *Default Deny* (`E0501`).
  - Slices inmutables cero-copia verificados por límites (`&[T]`, `v[a..b]`, `s[a..b]`, `v.as_slice()`, `.get()`, `for x in s`) con trap determinista `AbiStatus::IndexOutOfBounds (9)` y procedencia de préstamos NLL (`E0403`/`E0404`).
- **`HashMap<K, V>` Determinista, Primitivas de Texto, Parsing Seguro y `std::text` (`M14`, `VELO-SPEC-017`):**
  - `HashMap<K, V>` de direccionamiento abierto con preservación del orden de inserción y hash FNV-1a de 64 bits sobre claves `String`, `Int64`, `Bool` y `Decimal` canónico (`1.0 == 1.00`), valores `V` arbitrarios, validación estática de clave (`E0313`), Ownership Move (`E0401`–`E0403`) y `.keys()` / `.values()` deterministas entre WASM y LLVM Nativo.
  - Primitivas deterministas de `String` (`.trim()`, `.starts_with()`, `.ends_with()`, `.to_upper()`, `.to_lower()`, `.split()`), parsing explícito seguro (`Decimal::parse` / `Int64::parse -> Result<T, Error>` con `AbiStatus::InvalidFormat (5)` y `Overflow (1)`), y módulo [`std::text`](standard_library/core/text.velo) en VELO puro (`parse_decimal`, `parse_i64`, `is_blank`, `normalize_code`, `join`, `split_csv_line`, `parse_decimal_csv`).
- **Concurrencia Estructurada (`M15`, `VELO-SPEC-018`):**
  - `TaskGroup<T>` con política **`fail_fast`** por defecto (`TaskGroup::<T>::new()`) y modo explícito `collect_all`, `CancelToken` cooperativo (`is_cancelled()`, `check()?` → `AbiStatus::TaskCancelled (11)`), espera obligatoria de limpieza (`spawn_with_cleanup`), preservación de errores secundarios de tareas y limpiezas (`TaskReport<T>`), códigos explícitos `Error::from_code` / `.code()` y núcleo `#![no_std]` sin `unsafe` `velo-rt-task`.
  - Efecto *Default Deny* **`concurrency.task`** verificado directa y transitivamente (`E0501`) junto con seguridad de ciclo de vida por Ownership (`g.run()` consume `g` → `E0402` si se reutiliza).
- **Interoperabilidad Universal Nivel 1 y Nivel 2 (`M11`, `M16`, `VELO-SPEC-014`, `VELO-SPEC-019`):**
  - Importaciones `extern "C" { ... }` y exportaciones sin mangling `pub extern "C" fn ...` con soporte para escalares Nivel 1 (`Int64`, `Float64`, `Bool`, `Unit`) y tipos Nivel 2 **`Decimal` exacto de 128 bits (`VeloDecimal`)** + **`#[repr(C)]` structs planos** (validación estricta `E0601`/`E0602` rechazando tipos no FFI-safe, structs `#[repr(C)]` vacíos o genéricos y atributos inválidos).
  - Efecto *Default Deny* `ffi.unsafe` verificado transitivamente (`E0501`) y restringido exclusivamente al perfil `--profile systems` (`E0502`).
  - Generador determinista de cabeceras C99/C++11 (`--emit-c-header` con `VeloDecimal` + `typedef struct` en orden topológico + convención ABI portable `const T*` / `T* out`), salida de objeto nativo `.o` + `--link <archivo.c|o|a>`, y generador cero dependencias de bindings WebAssembly ES Module + TypeScript (`--emit-web-bindings` → `.mjs` + `.d.ts` con decimales `BigInt` exactos y códecs de structs vía `__velo_alloc`).
- **Enteros de Ancho Fijo, Operadores Bit a Bit, `Bytes`/UTF-8 y SHA-256 en VELO Puro (`M17`, `VELO-ADR-008`, `VELO-SPEC-020`):**
  - Ejecución completa en ambos backends de los 8 tipos enteros de ancho fijo (`Int8..Int64`, `UInt8..UInt64`) con overflow verificado (`AbiStatus::Overflow (1)`), operadores bit a bit (`&`, `|`, `^`, `~`, `<<`, `>>` con desambiguación limpia frente a genéricos anidados como `Vec<Vec<UInt8>>`), operaciones modulares explícitas (`.wrapping_add/sub/mul`, `.rotate_left/right`) y conversiones explícitas sin pérdida silenciosa (`from_*`, `try_from_* -> Result`, `.wrapping_to_*`).
  - Buffers contiguos de 1 byte por elemento `Bytes` (`Vec<UInt8>`), `String::as_bytes()`, `String::byte_at()` en O(1), `String::from_utf8()` con validación estricta RFC 3629 (`AbiStatus::InvalidUtf8 (17)`) y módulo [`std::hash`](standard_library/core/hash.velo) (`sha256_bytes`, `sha256_hex`, `bytes_to_hex`) verificado contra vectores oficiales NIST FIPS 180-4.
- **Heap Controlado (`Box<T>`), ADTs Recursivos, Slices Mutables `&mut [T]` y `HashSet<T>` (`M18`, `VELO-SPEC-021`):**
  - Propiedad única en heap `Box<T>` (`Box::new`, `.as_ref()`, `.as_mut()`, `.set()`, `.into_inner()`, `*b` sobre `Copy`, semántica Move `E0402`, `E0312` sobre `Box<&T>`) habilitando `enum` AST y listas enlazadas `struct` recursivos seguros sin relajar `E0311` sobre recursión inline directa.
  - Slices mutables cero-copia verificados por límites `&mut [T]` (`v.as_mut_slice()`, `v.slice_mut(a, b)`, `ms[a..b]`, `ms[i] = val`, `ms.swap(i, j)`, `v.swap(i, j)`, `ms.as_slice()`) con trap determinista `AbiStatus::IndexOutOfBounds (9)` y exclusividad verificada por CFG/NLL (`E0401`/`E0402`/`E0403`/`E0404`).
  - `HashSet<T>` determinista con orden de inserción preservado (`String`, los 8 tipos enteros, `Bool` y `Decimal` canónico `1.0 == 1.00`; `E0313` para tipos no soportados) con `.insert()`, `.contains()`, `.remove()`, `.len()`, `.is_empty()`, `.to_vec()` e iteración `for`.
- **E/S Real de Sistema OS/WASI y Entropía Criptográfica bajo *Default Deny* (`M19`, `VELO-SPEC-022`):**
  - [`std::fs`](standard_library/core/fs.velo) (`read_bytes`, `read_to_string`, `write_bytes`, `write_string`, `exists`), [`std::io`](standard_library/core/io.velo) (`eprint`, `read_line`), [`std::env`](standard_library/core/env.velo) (`args`, `var`), [`std::process`](standard_library/core/process.velo) (`exit`) y [`std::crypto`](standard_library/core/crypto.velo) (`random_bytes` sobre WASI `random_get` / SO `arc4random_buf` y `/dev/urandom`, base para criptografía poscuántica `std::crypto::pqc`).
  - Protegido por efectos *Default Deny* en compilación (`fs.read`, `fs.write`, `io.stderr`, `io.stdin`, `env.read`, `process.exit`, `crypto.random` → `E0501`) y capacidades explícitas en `velo run` (`--allow-fs <dir>`, `--allow-env[=<KEY>]`, `--env <KEY=VAL>`, `--allow-random`, `-- <args>`) con protección anti-*path-traversal* (`PermissionDenied = 14`), importaciones WASI modulares y paridad bit-a-bit WASM vs LLVM Nativo.
- **Fundamentos del Perfil `VELO SYSTEMS` y Primitivas Criptográficas (`M20`, `VELO-SPEC-023`):**
  - Bloques auditables `unsafe { ... }` (sentencia y expresión) restringidos a `effects [sys.unsafe]` (`E0501`) y `--profile systems` (`E0502`), junto con punteros crudos `*const T` / `*mut T` (`Ptr::null`, `as_ptr`, `as_mut_ptr`, `is_null`, `as_const` y operaciones `read`/`write`/`offset`/`add`/`sub` exclusivas dentro de `unsafe` → `E0503`).
  - Allocator **`Arena`** determinista (`Arena::new`, `.capacity()`, `.used()`, `.remaining()`, `.alloc_bytes(size, align) -> Result<&mut [UInt8], Error>`, `.alloc_raw(size, align)`, `.reset()` O(1) y `.reset_zeroize()`) protegido por procedencia de préstamos CFG/NLL (`E0403` ante reset con slice activo, `E0404` ante retorno colgante, `AbiStatus::OutOfMemory = 15`).
  - Primitivas de memoria y tiempo constante en [`std::crypto`](standard_library/core/crypto.velo): borrado volátil `zeroize(&mut [UInt8])` (resistente a optimizaciones LLVM `-O1`/`-O2`), `ct_eq(&[UInt8], &[UInt8])` sin salida temprana y `ct_select_u8` / `ct_select_i16` / `ct_select_u32` sin ramas para el futuro motor poscuántico `std::crypto::pqc`.
- **Prueba de Preparación para *Self-Hosting* (`M21`, `VELO-SPEC-024`):**
  - Mini-compilador e intérprete de expresiones decimales exactas completo escrito 100% en VELO puro ([`examples/self_host_mini_compiler.velo`](examples/self_host_mini_compiler.velo)): lee fuentes desde disco vía `std::fs` bajo *Default Deny*, verifica huella con `std::hash::sha256_hex`, analiza léxicamente sobre `Bytes` UTF-8, construye ASTs recursivos `Box<Expr>` con `impl Parser`, resuelve símbolos con `HashSet`/`HashMap`, evalúa decimales exactos de 128 bits y limpia memoria scratch con `Arena::reset_zeroize()`.
- **Suite Completa de Criptografía Poscuántica y Bóveda Financiera en VELO Puro (`M22–M25`, `VELO-SPEC-025`–`028` — `v0.5.0`):**
  - [`std::sha3`](standard_library/core/sha3.velo) (NIST **FIPS 202** `Keccak-f[1600]`, `sha3_256`, `sha3_512`, `shake128`, `shake256`), [`std::crypto::aead`](standard_library/core/aead.velo) (**RFC 8439 `AEAD_CHACHA20_POLY1305`** con Poly1305 sin ramas en extremidades de 26 bits), [`std::crypto::pqc`](standard_library/core/pqc.velo) (NIST **FIPS 203 `ML-KEM-768`**: `ek` 1,184 B / `dk` 2,400 B / `ct` 1,088 B / `ss` 32 B + sobres sellados **`VPQ\x01`** `pqc_seal`/`pqc_open`) y [`std::crypto::pqc_dsa`](standard_library/core/pqc_dsa.velo) (firmas digitales NIST **FIPS 204 `ML-DSA-65`**: `pk` 1,952 B / `sk` 4,032 B / `sig` 3,309 B con NTT Montgomery sobre $q=8380417$, contexto de dominio y firma determinista o *hedged* con CSPRNG) — todo escrito 100% en VELO puro sin dependencias criptográficas externas.
  - Incluye aritmética modular Barrett/Montgomery y compresión/`Decompose` sin ramas ni divisiones, NTT/InvNTT *in-place*, validaciones canónicas FIPS 203 §7.2/§7.3 y FIPS 204 (`InvalidFormat = 5`), rechazo implícito y verificación en tiempo constante (`ct_eq` + `ct_select_*`), borrado volátil `zeroize` sobre secretos intermedios, tipos Move (`E0402`) y efecto *Default Deny* `effects [crypto.random]` (`--allow-random`) — verificado con **interoperabilidad en vivo contra OpenSSL 3.6.2** (`openssl pkeyutl -decap` / `-verify`) en WASM/WASI y LLVM Nativo (`O0`/`O1`), demostrado de extremo a extremo en [`examples/pqc_financial_vault.velo`](examples/pqc_financial_vault.velo).
- **Compilador *Self-Hosting* `veloc` Etapa 1 — Lexer, Parser, AST y Verificador Estático/Decimal en 100% VELO Puro (`M28–M29`, `VELO-SPEC-031`, `VELO-SPEC-032`):**
  - Paquete compilador multi-archivo en VELO puro ([`veloc/velo.toml`](veloc/velo.toml) + los 8 módulos [`veloc/src/{span,diag,token,lexer,ast,parser,checker,main}.velo`](veloc/src/main.velo)) implementando el lexer completo `VELO-SPEC-001` (decimales exactos base-10 preservados verbatim, `0x`/`0b`/`0o`, sufijos enteros/flotantes, comentarios `/* */` anidados, `E0001..E0005`), AST tipado en arena, parser Pratt + descenso recursivo completo (genéricos `>>`, *struct shorthand*, tuplas `.0.1`, `match`, *closures*, `unsafe`, `extern "C"`, `#[repr(C)]`, recuperación multi-error `E0101..E0103`) y analizador estático/decimal (`checker.velo`: alcance léxico `E0201`, verificación de tipos `E0301`, cero conversiones implícitas `E0302`, aridad `E0303`, prohibición `/` en decimales `E0305`, separación de monedas `E0306`, inmutabilidad por defecto `E0401`, efectos *Default Deny* `E0501` y advertencias de `Result` sin usar `W0101` + `--deny unused-result`).
  - CLI JSON RFC 8259 determinista (`self-check`, `lex`, `parse [--ast]`, `check [--deny unused-result]`) con resolución transitiva de módulos locales y `std::*`, **verificando sus 8 propios módulos `veloc/src/*.velo` y ejemplos insignia** con 0 errores y paridad bit-a-bit entre WASM/WASI (`42.99 ms` sobre `checker.velo`) y LLVM Nativo (`43.38 ms`).
- **Toolchain Integrado (`velo`), Servidor LSP Oficial (`M26`, `VELO-SPEC-029`) y `velo test` v2 (`M27`, `VELO-SPEC-030`):** `new`, `init`, `check`, `build`, `run`, **`test`** (pruebas basadas en propiedades en VELO puro [`std::testing`](standard_library/core/testing.velo) con PRNG determinista SplitMix64 `Rng`, *shrinking* automático de contraejemplos mínimos para `Decimal` exacto / `Int64` / `Bytes`, `--seed <u64>`, `--filter <substr>`, sandbox efímero aislado por caso `--mock-fs` / `--mock-fs-file`, `--mock-random` determinista y `--mock-all` en WASM y LLVM Nativo bajo *Default Deny* estricto), `fmt [--check]`, **`doc [ruta] [-o <salida.md>]`**, `lock [--check]`, **`lsp`** (servidor LSP 3.17 cero dependencias sobre `stdio` para VS Code, Neovim, Zed y Helix — ver [`editors/README.es.md`](editors/README.es.md)) y `doctor`.
- **Doble Backend Oficial con Paridad Bit-a-Bit:**
  - `wasm32-wasi` *(por defecto)*: binarios `.wasm` standalone de ~10.6 KB ejecutados en el sandbox *Default Deny* de Wasmtime, con exportación automática de `pub fn` / `pub extern "C" fn` e importaciones de host `"env"` para navegador y Node.js (ver [`examples/web/`](examples/web/index.html) y [`examples/interop/`](examples/interop/level2_exports.velo)).
  - `native` (`--target native`): LLVM IR enlazada estáticamente con `velo-rt-ffi` (`VELO_ABI_V0_4` `0x0000_0400` sobre `#![no_std]` `velo-rt-decimal`).
- **Cero dependencias externas de terceros** en los 25 crates del workspace Rust (`unsafe_code = "forbid"` en el compilador y núcleo del runtime; `AT-01..AT-36` verificados con 0 advertencias de Clippy).

---

## Índice de Documentación

| Documento | Español | English |
|---|---|---|
| Guía de Inicio Rápido y CLI | [`docs/GETTING_STARTED.es.md`](docs/GETTING_STARTED.es.md) | [`docs/GETTING_STARTED.md`](docs/GETTING_STARTED.md) |
| Recorrido del Lenguaje (`v0.6.0`) | [`docs/LANGUAGE_TOUR.es.md`](docs/LANGUAGE_TOUR.es.md) | [`docs/LANGUAGE_TOUR.md`](docs/LANGUAGE_TOUR.md) |
| Registro de Cambios (`v0.1.0` → `v0.6.0`) | [`CHANGELOG.es.md`](CHANGELOG.es.md) | [`CHANGELOG.md`](CHANGELOG.md) |
| Benchmarks Reproducibles | [`benchmarks/RESULTS.es.md`](benchmarks/RESULTS.es.md) | [`benchmarks/RESULTS.md`](benchmarks/RESULTS.md) |
| Política de Seguridad | [`SECURITY.es.md`](SECURITY.es.md) | [`SECURITY.md`](SECURITY.md) |
| Integración con Editores (`velo lsp`) | [`editors/README.es.md`](editors/README.es.md) | [`editors/README.md`](editors/README.md) |
| Registro Auditado de Especificaciones | [`SPECIFICATIONS/REGISTRY.md`](SPECIFICATIONS/REGISTRY.md) | [`SPECIFICATIONS/REGISTRY.md`](SPECIFICATIONS/REGISTRY.md) |

---

## Inicio Rápido

```zsh
# Compilar la CLI de VELO y el runtime FFI nativo
cargo build --bin velo && cargo build -p velo-rt-ffi
./target/debug/velo doctor

# Ejecutar los ejemplos de referencia verificados (sandbox Default-Deny WASM/WASI)
./target/debug/velo run examples/hello.velo
./target/debug/velo run examples/decimal_exact.velo
./target/debug/velo run examples/structs_and_impl.velo
./target/debug/velo run examples/enums_and_match.velo
./target/debug/velo run examples/stdlib_finance.velo
./target/debug/velo run examples/collections_and_for.velo
./target/debug/velo run examples/generics_and_traits.velo
./target/debug/velo run examples/closures_and_slices.velo
./target/debug/velo run examples/hashmap_and_text.velo
./target/debug/velo run examples/structured_concurrency.velo
./target/debug/velo run examples/bytes_and_sha256.velo
./target/debug/velo run examples/box_slices_and_hashset.velo
./target/debug/velo run --allow-fs /tmp --env VELO_APP=vault --allow-random \
  examples/os_io_and_csprng.velo -- /tmp/velo_m19_demo.txt
./target/debug/velo run --profile systems examples/systems_arena_and_crypto.velo
./target/debug/velo run examples/self_host_mini_compiler.velo
./target/debug/velo run --allow-random examples/pqc_ml_kem_768.velo
./target/debug/velo run --allow-random examples/pqc_sealed_envelope.velo
./target/debug/velo run --allow-random examples/pqc_ml_dsa_65.velo
./target/debug/velo run --allow-fs /tmp --env VELO_VAULT=1 --allow-random \
  examples/pqc_financial_vault.velo -- /tmp/velo_vault.vpq
./target/debug/velo run examples/property_testing_financial.velo
./target/debug/velo test --mock-all --seed 2026 examples/property_testing_financial.velo
./target/debug/velo run veloc/src/main.velo
./target/debug/velo run --allow-fs . --allow-env veloc/src/main.velo -- parse --ast veloc/src/parser.velo
./target/debug/velo run --allow-fs . --allow-env veloc/src/main.velo -- check veloc/src/main.velo
./target/debug/velo run --allow-fs . --allow-env veloc/src/main.velo -- check veloc/src/checker.velo

# Ejecutar los mismos programas en binario nativo vía LLVM
./target/debug/velo run --target native examples/structs_and_impl.velo
./target/debug/velo run --target native examples/enums_and_match.velo
./target/debug/velo run --target native examples/stdlib_finance.velo
./target/debug/velo run --target native examples/collections_and_for.velo
./target/debug/velo run --target native examples/generics_and_traits.velo
./target/debug/velo run --target native examples/closures_and_slices.velo
./target/debug/velo run --target native examples/hashmap_and_text.velo
./target/debug/velo run --target native examples/structured_concurrency.velo
./target/debug/velo run --target native examples/bytes_and_sha256.velo
./target/debug/velo run --target native examples/box_slices_and_hashset.velo
./target/debug/velo run --target native --allow-fs /tmp --env VELO_APP=vault --allow-random \
  examples/os_io_and_csprng.velo -- /tmp/velo_m19_demo.txt
./target/debug/velo run --target native --profile systems examples/systems_arena_and_crypto.velo
./target/debug/velo run --target native examples/self_host_mini_compiler.velo
./target/debug/velo run --target native --allow-random examples/pqc_ml_kem_768.velo
./target/debug/velo run --target native --allow-random examples/pqc_sealed_envelope.velo
./target/debug/velo run --target native --allow-random examples/pqc_ml_dsa_65.velo
./target/debug/velo run --target native --allow-fs /tmp --env VELO_VAULT=1 --allow-random \
  examples/pqc_financial_vault.velo -- /tmp/velo_vault.vpq
./target/debug/velo test --target native --mock-all --seed 2026 examples/property_testing_financial.velo
./target/debug/velo run --target native --allow-fs . --allow-env veloc/src/main.velo -- check veloc/src/checker.velo

# Interoperabilidad Nivel 1 y Nivel 2 C-ABI y WebAssembly (`M11`, `M16`)
./target/debug/velo run --target native --profile systems \
  --link examples/interop/c_helper.c examples/interop/c_calls.velo
./target/debug/velo run --target native --profile systems \
  --link examples/interop/c_level2_helper.c examples/interop/c_level2_calls.velo
./target/debug/velo build --target native --emit-c-header /tmp/level2_exports.h \
  examples/interop/level2_exports.velo -o /tmp/level2_exports.o
./target/debug/velo build --emit-web-bindings /tmp/velo_web_l2 \
  examples/interop/level2_exports.velo -o /tmp/velo_web_l2/level2_exports.wasm

# Generar documentación API en Markdown (`velo doc`)
./target/debug/velo doc standard_library/core -o /tmp/velo_std_api.md
```

### Demo HTML + WebAssembly en el Navegador

Abre [`examples/web/index.html`](examples/web/index.html) directamente o sírvelo localmente por HTTP:

```zsh
python3 -m http.server 8080 --directory examples/web
# Abrir http://localhost:8080
```
