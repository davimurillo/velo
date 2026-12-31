<p align="center">
  <img src="docs/assets/velo-logo.jpg" alt="Logo del Lenguaje de Programación VELO" width="240" />
</p>

# VELO — Lenguaje Versátil de Ingeniería y Operaciones (*Versatile Engineering Language & Operations*)

> 🌐 **Idioma / Language:** [English (`README.md`)](README.md) | **Español**
>
> **Versión Publicada:** `v0.7.0` — compilador *self-hosting* [`veloc`](veloc/velo.toml) completo con punto fijo bit-a-bit (`VELO-SPEC-033`–`VELO-SPEC-037`) · **Licencia:** Dual `MIT OR Apache-2.0` ([`VELO-ADR-006`](SPECIFICATIONS/ADR/ADR-006-license-and-v0-2-abi.md))

---

## ¿Qué es VELO? (Explicado de forma sencilla)

**VELO** es un lenguaje de programación independiente pensado para que cualquier proyecto pueda tener **velocidad, seguridad y cuentas exactas** en un mismo lugar, sin necesidad de ser experto en sistemas complejos.

Cada letra de **VELO** resume para qué fue creado:

- **V — Versatile (*Versátil*):** Funciona en páginas web, aplicaciones de escritorio, servidores, sistemas financieros e industria.
- **E — Engineering (*Ingeniería*):** Diseñado para que los cálculos importantes nunca pierdan precisión y la memoria sea segura desde la base.
- **L — Language (*Lenguaje*):** Un lenguaje propio con su propia sintaxis, bibliotecas y compilador (`velo` y su compilador escrito en sí mismo [`veloc`](veloc/src/main.velo)), no un simple traductor sobre JavaScript u otro lenguaje.
- **O — Operations (*Operaciones*):** Pensado para sistemas donde los fallos cuestan dinero o seguridad: facturación, contabilidad, automatización, bancos y servicios empresariales.

---

## ¿Qué problemas resuelve VELO en la vida real?

| Problema común en otros lenguajes | Cómo lo resuelve VELO |
|---|---|
| **1. "¿Por qué `0.1 + 0.2` da `0.30000000000000004`?"**<br>La mayoría de lenguajes usa decimales binarios aproximados que introducen errores de centavos en cobros e impuestos. | **Cuentas exactas por defecto.** En VELO, `0.1 + 0.2` es **siempre `0.3`**, incluye redondeos bancarios reales (`HALF_EVEN`, `HALF_UP`, etc.) e impide mezclar monedas (`USD` + `EUR`) por error antes de ejecutar el programa. |
| **2. "¿Cómo evito que un programa lea archivos privados sin permiso?"**<br>En muchos entornos cualquier script puede tocar tu disco o tus contraseñas en silencio. | **Seguridad por permisos (*Default Deny*).** Un programa en VELO no puede leer archivos, escribir en disco ni consultar secretos a menos que tú le des permiso expreso al ejecutarlo (como los permisos de tu teléfono). |
| **3. "Los lenguajes rápidos son difíciles y los fáciles son lentos."**<br>Normalmente hay que elegir entre sintaxis cómoda o máximo rendimiento. | **Sintaxis clara y velocidad nativa.** VELO compila tu código en paquetes web diminutos (`~10 KB` WebAssembly) o en programas nativos muy rápidos para Mac y Linux, sin motores pesados en segundo plano. |
| **4. "La seguridad moderna depende de decenas de librerías externas."**<br>Agregar paquetes de terceros abre la puerta a incompatibilidades o fallos de seguridad. | **Todo incluido sin dependencias externas.** Incluye pruebas automáticas, formateador de código, asistente para editores (`velo lsp`) y cifrado poscuántico integrado directamente en VELO puro. |

Así de legible se ve un cálculo financiero exacto en VELO:

```velo
fn main() -> Result<Unit, DecimalError> effects [io.stdout] {
    let precio = 0.1
    let envio  = 0.2
    let total  = precio + envio

    assert(total == 0.3)   // ¡Siempre exacto! Cero errores ocultos de redondeo.
    print(total)           // Muestra: 0.3
    return Ok(())
}
```

---

## Cómo Instalar VELO (Paso a Paso)

Solo necesitas tres herramientas estándar en **macOS** o **Linux**:
1. **Git** (para descargar el repositorio).
2. **Rust** (necesario para compilar la herramienta `velo` desde la fuente — se instala con un comando oficial desde [rustup.rs](https://rustup.rs/): `curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh`).
3. **Compilador de C** (en macOS ejecuta `xcode-select --install`; en Ubuntu/Debian instala `build-essential`).

Luego ejecuta estos pasos en tu terminal:

```zsh
# 1. Entra a la carpeta del proyecto Velo que descargaste
cd Velo

# 2. Compila la herramienta CLI y el runtime (la primera vez tarda un par de minutos)
cargo build --release --bin velo && cargo build --release -p velo-rt-ffi

# 3. Comprueba que todo quedó listo
./target/release/velo doctor
```

> **Consejo:** Si quieres usar `velo` desde cualquier carpeta sin escribir `./target/release/`, agrega la carpeta `target/release` a tu `PATH` (por ejemplo en `~/.zshrc`: `export PATH="$PWD/target/release:$PATH"`).

---

## Cómo Usar VELO en 3 Minutos

### 1. Ejecuta tus primeros ejemplos

```zsh
# Tu primer Hola Mundo (en sandbox seguro por defecto)
./target/release/velo run examples/hello.velo

# Prueba de decimales financieros exactos (0.1 + 0.2 == 0.3 y redondeos bancarios)
./target/release/velo run examples/decimal_exact.velo
```

### 2. Prueba la demo interactiva en tu navegador web

Abre una calculadora de facturación ejecutando VELO compilado a WebAssembly dentro de una página HTML:

```zsh
python3 -m http.server 8080 --directory examples/web
# Abre http://localhost:8080 en tu navegador
```

### 3. Crea tu propio proyecto desde cero

```zsh
./target/release/velo new mi_tienda
cd mi_tienda
../target/release/velo run
../target/release/velo test
```

### Resumen de Comandos Principales

| Comando | Para qué sirve |
|---|---|
| `velo new <nombre>` | Crea un proyecto nuevo listo con código inicial y pruebas |
| `velo check <archivo.velo>` | Revisa errores de tipos, divisas, memoria y permisos antes de ejecutar |
| `velo run <archivo.velo>` | Ejecuta tu programa de forma segura (usa `--allow-fs <carpeta>` si necesita leer/escribir archivos) |
| `velo build <archivo.velo>` | Genera un programa `.wasm` listo para compartir (o `--target native` para ejecutable nativo Mac/Linux) |
| `velo test <ruta>` | Ejecuta todas las pruebas `test_*` del proyecto |
| `velo fmt <ruta>` | Ordena y formatea tu código VELO automáticamente |
| `velo doctor` | Revisa si el sistema y las herramientas están funcionando bien |

---

## Dónde Aprender Más (Documentación)

| Guía | Español | English |
|---|---|---|
| Guía Completa de Instalación y Comandos | [`docs/GETTING_STARTED.es.md`](docs/GETTING_STARTED.es.md) | [`docs/GETTING_STARTED.md`](docs/GETTING_STARTED.md) |
| Recorrido Completo del Lenguaje | [`docs/LANGUAGE_TOUR.es.md`](docs/LANGUAGE_TOUR.es.md) | [`docs/LANGUAGE_TOUR.md`](docs/LANGUAGE_TOUR.md) |
| Benchmarks de Velocidad (vs C, Rust, Bun, Python, Node.js, Blood y Rattle) | [`benchmarks/RESULTS.es.md`](benchmarks/RESULTS.es.md) | [`benchmarks/RESULTS.md`](benchmarks/RESULTS.md) |
| Historial de Versiones e Hitos | [`CHANGELOG.es.md`](CHANGELOG.es.md) | [`CHANGELOG.md`](CHANGELOG.md) |
| Configuración en Editores (`VS Code`, `Neovim`, `Zed`, `Helix`) | [`editors/README.es.md`](editors/README.es.md) | [`editors/README.md`](editors/README.md) |
| Política de Seguridad | [`SECURITY.es.md`](SECURITY.es.md) | [`SECURITY.md`](SECURITY.md) |
| Registro Auditado de Especificaciones | [`SPECIFICATIONS/REGISTRY.md`](SPECIFICATIONS/REGISTRY.md) | [`SPECIFICATIONS/REGISTRY.md`](SPECIFICATIONS/REGISTRY.md) |

<details>
<summary><strong>Para Desarrolladores: Detalles Técnicos y Arquitectura Verificada (`v0.7.0` + `veloc` `VELO-SPEC-033`–`037`)</strong></summary>

- **Pipeline del Compilador:** `VELO Source` → Lexer → Parser Pratt/descenso recursivo → AST → Resolución de nombres → Verificador de tipos y decimales exactos → Verificador de Ownership & Borrowing (CFG + NLL, sin GC obligatorio) → Efectos *Default Deny* transitivos (perfiles `easy`/`pro`/`systems`) → `VELO IR` → Optimizador → **WebAssembly/WASI** o **LLVM Nativo** (`VELO_ABI_V0_4` sobre `#![no_std]` `velo-rt-decimal`). Cero dependencias Rust de terceros en los 25 crates del workspace.
- **Motor Decimal Nativo:** Aritmética exacta de 128 bits base 10 (`38` dígitos, cero `Float64`), `Decimal<P, S>`, 6 modos de redondeo (`HALF_UP`, `HALF_EVEN`, `DOWN`, `UP`, `FLOOR`, `CEILING`), `div_exact`/`div_round`, `Money<C>`, `Percentage`, `Rate<From, To>` y `DynamicMoney`.
- **Biblioteca Estándar (`14` módulos en VELO puro en `standard_library/core/`):** `math`, `finance`, `text`, `hash` (SHA-256), `sha3` (FIPS 202), `testing` (*shrinking* con SplitMix64 y `--mock-fs`/`--mock-random`), `fs`, `io`, `env`, `process`, `crypto` (`zeroize`, `ct_eq`, CSPRNG OS/WASI), `crypto::aead` (ChaCha20-Poly1305), `crypto::pqc` (`ML-KEM-768` + `VPQ\x01`) y `crypto::pqc_dsa` (`ML-DSA-65`, verificada contra OpenSSL 3.6.2).
- **Concurrencia e Interop:** `TaskGroup<T>` (`fail_fast` + `CancelToken`), FFI C99/C++11 (`--emit-c-header`, `#[repr(C)]`), bindings JS/TS para WebAssembly (`--emit-web-bindings`) y servidor LSP 3.17 cero-dependencias (`velo lsp`).
- **Compilador *Self-Hosting* [`veloc/`](veloc/velo.toml) (100% VELO Puro — 16 Módulos):**
  - **Etapa 1 (`VELO-SPEC-031`, `VELO-SPEC-032`):** Lexer completo, AST en arena, parser Pratt y verificador estático/decimal/efectos (`veloc check [--deny unused-result]`).
  - **Etapa 2 Parte 1 (`VELO-SPEC-033`, `v0.7.0`):** `VELO IR` tipada SSA/CFG + `verify_ir` (`E0901`), emisor binario WebAssembly 1.0 en VELO puro (`wasm_bin.velo`), backend entero `BigU512`/`Decimal128` para WASM/WASI (`codegen_wasm.velo`) y subcomandos `veloc emit-ir` / `veloc build` generando binarios `.wasm` ejecutables directamente en Wasmtime.
  - **Etapa 2 Parte 2 (`VELO-SPEC-034`, `v0.7.0`):** Tipos compuestos (`struct`/`impl`, `enum`/`match`, tuplas, `Option`), colecciones dinámicas (`Vec`, `Bytes`, `&[T]`/`&mut [T]`, `HashMap`, `HashSet`), enteros fijos, WASI Preview 1 modular *Default Deny* (`codegen_rt_wasi.velo`), compilación de `std::hash` en VELO puro y **autocompilación de punto fijo bit-a-bit (`veloc2.wasm == veloc3.wasm`)**.
  - **Etapa 3 Parte 1 (`VELO-SPEC-035`, `v0.7.0`):** Generics monomorfizados, `trait` e `impl Trait for Type` condicional (`generics.velo`), funciones `fn(...)`, *closures* capturantes (`call_indirect` + secciones Table/Element de WASM) y `.filter`/`.map`/`.fold`, heap `Box<T>` con ADTs recursivos y hash canónico de `Decimal`, más `--profile systems` (`unsafe`, punteros `*const T`/`*mut T`, `Arena` y `std::crypto` en `codegen_rt_sys.velo` + WASI `random_get`).
  - **Etapa 3 Parte 2 (`VELO-SPEC-036`, `v0.7.0`):** `extern "C"` FFI (importaciones `"env"` y exportaciones C-ABI sin *mangling*), concurrencia estructurada cooperativa (`TaskGroup<T>`, `CancelToken`, `TaskReport<T>` en `codegen_rt_task.velo`) y carga de módulos `std::*` en VELO puro (`std::text`, `std::math`, `std::finance`, `std::hash`, `std::sha3`, `std::testing`) con paridad completa del lenguaje.
  - **Lanzamiento `v0.7.0` (`VELO-SPEC-037`):** Punto fijo de bootstrap de tres vías (`veloc2.wasm == veloc3.wasm ==` salida de `veloc` LLVM Nativo) y Benchmark 6: `veloc` nativo compila sus 16 módulos en `~0.36 s` (`1.19x` frente a Stage 0 en Rust).

</details>
