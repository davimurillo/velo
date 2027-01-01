# VELO-SPEC-012: Módulos Multi-Archivo (`import`), Visibilidad `pub`, `std::core` y `velo.lock` (`v0.2.0`)

- **ID:** `VELO-SPEC-012`
- **Versión:** `0.2.0`
- **Estado:** `VERIFIED`
- **Dependencias:** `VELO-SPEC-002`, `VELO-SPEC-007`, `VELO-SPEC-009`, `VELO-SPEC-010`, `VELO-SPEC-011`

## 1. Propósito

Especificar la arquitectura de compilación multi-archivo de VELO `v0.2.0`:

1. Sentencia `import` explícita (selectiva, calificada y con alias).
2. Resolución determinista de grafos de módulos locales, de biblioteca estándar (`std::*`) y de dependencias locales declaradas en `velo.toml`.
3. Detección estática de módulos faltantes (`E0204`), ciclos de importación (`E0205`) y violaciones de visibilidad privada (`E0206`).
4. Primera biblioteca estándar verificada en VELO puro (`standard_library/core/`: `std::math` y `std::finance`).
5. Dependencias locales por ruta (`path = "..."`) y archivo de bloqueo reproducible `velo.lock` con hashes SHA-256 (FIPS 180-4).

## 2. Gramática Formal (Extensión a `VELO-SPEC-002`)

```ebnf
Item         ::= ... | ImportDecl ;
ImportDecl   ::= "import" ModulePath [ ImportSpec ] ;
ModulePath   ::= Ident { "::" Ident } ;
ImportSpec   ::= "as" Ident
               | "{" Ident { "," Ident } [ "," ] "}" ;
```

Ejemplos válidos:
```velo
import std::math { abs, clamp }
import std::finance { TaxMode, TaxBreakdown, compute_tax }
import billing::tax
import billing::discounts as disc
```

## 3. Resolución de Módulos y Seguridad de Rutas

Dado un archivo raíz `entry` (con directorio base `root_dir`) y un manifiesto opcional `velo.toml`:

1. **Biblioteca estándar (`std::...`):**
   - `std::math` resuelve al módulo canónico `standard_library/core/math.velo`.
   - `std::finance` resuelve al módulo canónico `standard_library/core/finance.velo`.
2. **Dependencias locales por ruta (`velo.toml`):**
   - Si el primer segmento coincide con una dependencia `name = { path = "..." }` en `[dependencies]`:
     - `import name` resuelve a `<dep_root>/src/lib.velo` (o `<dep_root>/<dep_manifest.entry>`).
     - `import name::sub` resuelve a `<dep_root>/src/sub.velo` (o `<dep_root>/src/sub/mod.velo`).
3. **Módulos del proyecto actual:**
   - `import a::b` resuelve a `<root_dir>/a/b.velo` o `<root_dir>/a/b/mod.velo`.
4. **Restricciones de seguridad y determinismo:**
   - Los segmentos de ruta son estrictamente identificadores léxicos; jamás se permiten rutas relativas padre (`..`) ni rutas absolutas en sentencias `import`.
   - Si un módulo no existe → error **`E0204`**.
   - Si existe una dependencia circular (`A -> B -> A` o auto-importación `A -> A`) → error **`E0205`**.

## 4. Visibilidad y Aislamiento de Espacios de Nombres

1. **Privado por defecto:** Toda declaración top-level (`fn`, `struct`, `enum`, `const`, `type`) sin modificador `pub` es estrictamente privada a su archivo/módulo.
2. **Importación y acceso calificado (`E0206`):**
   - `import mod { sym }` y `mod::sym` requieren que `sym` exista en `mod` (`E0201` si no existe) y esté marcado como `pub` (`E0206` si es privado).
3. **Sin colisiones entre módulos:**
   - Dos módulos distintos pueden declarar funciones o tipos privados con el mismo nombre sin conflictos.
   - Los `Span`s y `FileId`s originales de cada archivo se preservan intactos en el `SourceMap` para diagnósticos precisos por archivo y línea.
4. **Efectos y Ownership trans-módulo:**
   - Las reglas de `velo-ownership` (`E0402–E0404`) y `velo-effects` (*Default Deny* transitivo, `E0501–E0502`) aplican de forma uniforme a través de todas las fronteras de módulo.

## 5. Biblioteca Estándar Inicial (`standard_library/core/`)

- **`std::math`:** genéricas `abs`, `min`, `max`, `clamp` para cualquier tipo numérico; se conservan por compatibilidad `abs_i64`, `min_i64`, `max_i64`, `clamp_i64`, `abs_dec`, `min_dec`, `max_dec`, `clamp_dec`. El resto de `std::math` y `std::random` se especifican en `VELO-SPEC-043`.
- **`std::finance`:** `TaxMode` (`Exclusive`, `Inclusive`), `TaxBreakdown`, `compute_tax`, `compute_tax_scaled`, `apply_discount`, `apply_discount_scaled`, `split_installment` (una cuota redondeada) y `split_exact` (cuotas que suman exactamente el total) (100% aritmética decimal exacta base-10, cero `Float64`).

## 6. Manifiesto VPM y `velo.lock` Determinista

- `[dependencies]` en `velo.toml` admite:
  - Versión SemVer: `pkg = "0.2.0"`
  - Dependencia local de ruta: `pkg = { path = "../pkg" }`
- `velo.lock` (`lock_version = 1`) registra el paquete raíz y todas las dependencias locales resueltas en orden lexicográfico con:
  - `name`, `version`, `source` (`root` o `path:<rel>`) y `sha256` (digest FIPS 180-4 sobre `velo.toml` + todos los `.velo` ordenados bajo `src/`).
- La verificación de lockfile detecta modificaciones no registradas con error explícito de integridad.

## 7. Diagnósticos Nuevos

| Código | Severidad | Significado |
|---|---|---|
| `E0204` | Error | Módulo importado no encontrado |
| `E0205` | Error | Ciclo de importación de módulos detectado |
| `E0206` | Error | Intento de importar o acceder a un símbolo privado de otro módulo |
