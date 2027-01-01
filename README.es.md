<p align="center">
  <img src="docs/assets/velo-logo.jpg" alt="Logo del Lenguaje de Programación VELO" width="240" />
</p>

# VELO — Lenguaje Versátil de Ingeniería y Operaciones (*Versatile Engineering Language & Operations*)

**El lenguaje donde el dinero es exacto por defecto y ningún programa toca tus archivos sin tu permiso.**

> 🌐 **Idioma / Language:** [English (`README.md`)](README.md) | **Español**
>
> **Versión Publicada:** `v0.9.0` — decimales exactos hasta 8 veces más rápidos en WebAssembly y una biblioteca estándar más amplia: fechas, números aleatorios, trigonometría, texto y cuotas exactas (`VELO-SPEC-041`–`VELO-SPEC-044`) · **Licencia:** Dual `MIT OR Apache-2.0` ([`VELO-ADR-006`](SPECIFICATIONS/ADR/ADR-006-license-and-v0-2-abi.md))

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

## ¿Qué tan rápido es VELO? (Mediciones reales)

VELO compila a código nativo con LLVM y, en las tareas para las que fue diseñado (dinero exacto, redondeo bancario y criptografía), **iguala o supera a C y Rust**. Además hace comprobaciones que esas referencias no hacen.

Las cifras son la mediana de 11 ejecuciones del programa completo, arranque incluido, en un Mac con Apple Silicon. Se miden con la rama de desarrollo `v0.8.0-dev`. Todas las implementaciones se ejecutan intercaladas y cada una debe producir **exactamente la misma salida**; si no, la medición se aborta.

| Qué se mide | VELO | Rust | C | Otros |
|---|---:|---:|---:|---|
| Contabilidad con decimales exactos (50.000 operaciones) | **2,90 ms** 🥇 | 3,22 ms | 3,81 ms | Python `decimal`: 27,6 ms · Node.js: 117 ms |
| Reparto en cuotas con redondeo bancario `HALF_EVEN` (20.000 cuotas) | **2,96 ms** 🥇 | 3,46 ms | 3,68 ms | Python: 26,4 ms · Node.js: 84 ms |
| Redondeo bancario a gran escala (2.000.000 cuotas) | **7,75 ms** 🥇 | 10,75 ms | 8,62 ms | — |
| Criptografía poscuántica completa (ML-KEM-768 + ChaCha20-Poly1305 + ML-DSA-65) | **5,94 ms** | — | 6,28 ms (OpenSSL) | — |
| Bucle de enteros (20 millones de iteraciones) | **80,9 ms** | 80,3 ms | 82,7 ms | Bun: 679 ms · Python: 1.584 ms · Node.js: 2.914 ms |

**Lo que hay detrás de estas cifras:**

- **Exacto y rápido a la vez.** Rust y C usan aquí enteros de escala fija programados a mano para el caso concreto, sin comprobar desbordamientos. VELO usa su tipo `Decimal` general de 38 dígitos: detecta el desbordamiento y no pierde precisión en ningún caso, y aun así es más rápido.
- **El compilador hace el trabajo difícil.** Deduce la escala de cada decimal y genera código entero especializado. Si un valor se acerca al límite, cambia en mitad de la ejecución a la ruta exacta, sin cambiar el resultado.
- **Criptografía poscuántica escrita 100% en VELO**, sin ensamblador ni librerías de C, a la par con OpenSSL, que sí usa rutinas en ensamblador. Ambas producen el mismo checksum, así que el resultado está verificado contra OpenSSL.
- **De 9 a 40 veces más rápido que Python y Node.js** en cálculos financieros exactos, y de 8 a 36 veces más rápido que Bun, Python y Node.js en bucles enteros.
- **Programas nativos diminutos:** un `hello world` pesa `~33 KB`, como en C, y arranca igual de rápido.
- **Un compilador que se compila a sí mismo** (`veloc`, escrito en VELO) en `~0,35 s`, al mismo ritmo que el compilador de arranque escrito en Rust.

Donde VELO aún no gana: en la contabilidad a gran escala (5 millones de operaciones), C tarda 3,5 ms, Rust 6,1 ms y VELO 7,7 ms. Ahí C y Rust conocen la escala al compilar, y su compilador reduce casi todo el bucle. Todos los detalles, incluidas las versiones WebAssembly, están en [`benchmarks/RESULTS.es.md`](benchmarks/RESULTS.es.md) y se pueden reproducir con `python3 benchmarks/run_benchmarks.py`.

---

## Cómo Instalar VELO (Paso a Paso)

En **macOS** (Apple Silicon o Intel) o **Linux** (x86_64 o ARM64, con glibc), ejecuta:

```sh
curl -fsSL https://raw.githubusercontent.com/davimurillo/velo/main/install.sh | sh
export PATH="$HOME/.velo/bin:$PATH"

velo new hola && cd hola
velo run
velo test
```

- Se instala en `~/.velo`, sin `sudo`, y verifica el SHA-256 de la descarga. Incluye todo lo que necesitan `velo run` y `velo test`.
- Pon la línea `export PATH` en tu `~/.zshrc` o `~/.bashrc` para conservarla.
- **Actualizar:** ejecuta el instalador otra vez. **Versión concreta:** `curl ... | VELO_VERSION=0.9.0 sh`.
- **Desinstalar:** `(cd ~/.velo && rm bin/velo lib/libvelo_rt_ffi.a libexec/wasmtime share/licenses/VELO share/licenses/wasmtime)`. Quita solo lo que añadió el instalador; otras herramientas también pueden usar `~/.velo`.
- Solo `velo build --target native` necesita un compilador de C: `xcode-select --install` en macOS, `clang` 15 o posterior en Linux.

<details>
<summary><strong>Compilar desde la fuente</strong></summary>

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

Al compilar desde la fuente también necesitas [`wasmtime`](https://wasmtime.dev/) en tu `PATH` para `velo run` y `velo test`.

</details>

---

## Cómo Usar VELO en 3 Minutos

### 1. Ejecuta tus primeros ejemplos

```zsh
# Desde la carpeta de este repositorio: Hola Mundo (en sandbox seguro por defecto)
velo run examples/hello.velo

# Prueba de decimales financieros exactos (0.1 + 0.2 == 0.3 y redondeos bancarios)
velo run examples/decimal_exact.velo
```

### 2. Prueba la demo interactiva en tu navegador web

Abre una calculadora de facturación ejecutando VELO compilado a WebAssembly dentro de una página HTML:

```zsh
python3 -m http.server 8080 --directory examples/web
# Abre http://localhost:8080 en tu navegador
```

### 3. Crea tu propio proyecto desde cero

```zsh
velo new mi_tienda
cd mi_tienda
velo run
velo test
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
<summary><strong>Para Desarrolladores: Detalles Técnicos y Arquitectura (`v0.9.0`, `VELO-SPEC-033`–`044`)</strong></summary>

- **Pipeline del Compilador:** `VELO Source` → Lexer → Parser Pratt/descenso recursivo → AST → Resolución de nombres → Verificador de tipos y decimales exactos → Verificador de Ownership & Borrowing (CFG + NLL, sin GC obligatorio) → Efectos *Default Deny* transitivos (perfiles `easy`/`pro`/`systems`) → `VELO IR` → Optimizador → **WebAssembly/WASI** o **LLVM Nativo** (`VELO_ABI_V0_4` sobre `#![no_std]` `velo-rt-decimal`). Cero dependencias Rust de terceros en los 25 crates del workspace.
- **Motor Decimal Nativo:** Aritmética exacta de 128 bits base 10 (`38` dígitos, cero `Float64`), `Decimal<P, S>`, 6 modos de redondeo (`HALF_UP`, `HALF_EVEN`, `DOWN`, `UP`, `FLOOR`, `CEILING`), `div_exact`/`div_round`, `Money<C>`, `Percentage`, `Rate<From, To>` y `DynamicMoney`.
- **Biblioteca Estándar (`16` módulos en VELO puro en `standard_library/core/`):** `math`, `finance`, `text`, `time`, `random`, `hash` (SHA-256), `sha3` (FIPS 202), `testing` (*shrinking* con SplitMix64 y `--mock-fs`/`--mock-random`), `fs`, `io`, `env`, `process`, `crypto` (`zeroize`, `ct_eq`, CSPRNG OS/WASI), `crypto::aead` (ChaCha20-Poly1305), `crypto::pqc` (`ML-KEM-768` + `VPQ\x01`) y `crypto::pqc_dsa` (`ML-DSA-65`, verificada contra OpenSSL 3.6.2).
- **Concurrencia e Interop:** `TaskGroup<T>` (`fail_fast` + `CancelToken`), FFI C99/C++11 (`--emit-c-header`, `#[repr(C)]`), bindings JS/TS para WebAssembly (`--emit-web-bindings`) y servidor LSP 3.17 cero-dependencias (`velo lsp`).
- **Compilador *Self-Hosting* [`veloc/`](veloc/velo.toml) (100% VELO Puro — 17 módulos):**
  - **Etapa 1 (`VELO-SPEC-031`, `VELO-SPEC-032`):** Lexer completo, AST en arena, parser Pratt y verificador estático/decimal/efectos (`veloc check [--deny unused-result]`).
  - **Etapa 2 Parte 1 (`VELO-SPEC-033`, `v0.7.0`):** `VELO IR` tipada SSA/CFG + `verify_ir` (`E0901`), emisor binario WebAssembly 1.0 en VELO puro (`wasm_bin.velo`), backend entero `BigU512`/`Decimal128` para WASM/WASI (`codegen_wasm.velo`) y subcomandos `veloc emit-ir` / `veloc build` generando binarios `.wasm` ejecutables directamente en Wasmtime.
  - **Etapa 2 Parte 2 (`VELO-SPEC-034`, `v0.7.0`):** Tipos compuestos (`struct`/`impl`, `enum`/`match`, tuplas, `Option`), colecciones dinámicas (`Vec`, `Bytes`, `&[T]`/`&mut [T]`, `HashMap`, `HashSet`), enteros fijos, WASI Preview 1 modular *Default Deny* (`codegen_rt_wasi.velo`), compilación de `std::hash` en VELO puro y **autocompilación de punto fijo bit-a-bit (`veloc2.wasm == veloc3.wasm`)**.
  - **Etapa 3 Parte 1 (`VELO-SPEC-035`, `v0.7.0`):** Generics monomorfizados, `trait` e `impl Trait for Type` condicional (`generics.velo`), funciones `fn(...)`, *closures* capturantes (`call_indirect` + secciones Table/Element de WASM) y `.filter`/`.map`/`.fold`, heap `Box<T>` con ADTs recursivos y hash canónico de `Decimal`, más `--profile systems` (`unsafe`, punteros `*const T`/`*mut T`, `Arena` y `std::crypto` en `codegen_rt_sys.velo` + WASI `random_get`).
  - **Etapa 3 Parte 2 (`VELO-SPEC-036`, `v0.7.0`):** `extern "C"` FFI (importaciones `"env"` y exportaciones C-ABI sin *mangling*), concurrencia estructurada cooperativa (`TaskGroup<T>`, `CancelToken`, `TaskReport<T>` en `codegen_rt_task.velo`) y carga de módulos `std::*` en VELO puro (`std::text`, `std::math`, `std::finance`, `std::hash`, `std::sha3`, `std::testing`) con paridad completa del lenguaje.
  - **Lanzamiento `v0.7.0` (`VELO-SPEC-037`):** Punto fijo de bootstrap de tres vías (`veloc2.wasm == veloc3.wasm ==` salida de `veloc` LLVM Nativo) y Benchmark 6: `veloc` nativo compila sus 16 módulos en `~0.36 s` (`1.19x` frente a Stage 0 en Rust).
  - **Lanzamiento `v0.8.0` (`VELO-SPEC-038`–`VELO-SPEC-040`):** `veloc` da los mismos errores que Stage 0 en un corpus diferencial de 305 programas (comprobador de ownership en VELO puro), `Decimal` nativo en línea y especializado por escala, binarios nativos de `~33 KB` y paquetes listos para macOS y Linux.
  - **Lanzamiento `v0.9.0` (`VELO-SPEC-041`–`044`):** `Decimal` desempaquetado y memoria liberada por llamada en WASM, `.to_string()`, `std::math` y `std::text` ampliados, `std::random`, y `std::time` con el efecto `clock.read` (`--allow-clock`).

</details>
