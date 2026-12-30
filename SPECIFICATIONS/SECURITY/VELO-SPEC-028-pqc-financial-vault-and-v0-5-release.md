# VELO-SPEC-028: Bóveda Financiera Poscuántica Integrada, Interoperabilidad en Vivo con OpenSSL 3.6.2, Benchmarks PQC y Cierre `VELO v0.5.0`

- **ID:** `VELO-SPEC-028`
- **Versión:** `0.5.0`
- **Estado:** `VERIFIED`
- **Dependencias:** `VELO-SPEC-024`, `VELO-SPEC-025`, `VELO-SPEC-026`, `VELO-SPEC-027`

## 1. Propósito

Cerrar formalmente la serie **`VELO v0.5.0`** (Hitos `M22–M25`, suite completa de Criptografía Poscuántica 100% en VELO puro) asegurando cuatro entregables reproducibles y auditables:

1. **Ejemplo Financiero-Poscuántico de Extremo a Extremo (`examples/pqc_financial_vault.velo`):**
   - Calcula una liquidación financiera exacta de 128 bits en base 10 (`Decimal`, `Money<USD>`, `RoundingMode::HALF_EVEN`, sin `Float64`).
   - Firma la orden de liquidación con **NIST FIPS 204 `ML-DSA-65`** (`std::crypto::pqc_dsa`, contexto `"velo-vault-v1"`).
   - Empaqueta `(orden || firma)` dentro de un sobre autenticado **`VPQ\x01`** (**NIST FIPS 203 `ML-KEM-768` + `SHAKE256` KDF + RFC 8439 `ChaCha20-Poly1305`**).
   - Persiste el sobre en disco vía `std::fs::write_bytes` / `read_bytes` bajo `--allow-fs` (con respaldo *Default Deny* determinista cuando corre sin capacidades), verifica integridad con `std::sha3::sha3_256_hex`, abre el sobre, valida la firma `ML-DSA-65`, confirma exactitud financiera y limpia todas las claves secretas con `std::crypto::zeroize`.
2. **Interoperabilidad Real en Vivo con OpenSSL 3.6.2 (`AT-32b`):**
   - Verifica interoperabilidad directa en vivo entre un programa compilado por VELO y el binario real del sistema `openssl 3.6.2` (`openssl pkeyutl -verify` verificando una firma `ML-DSA-65` producida en vivo por VELO, y `openssl pkeyutl -decap` desencapsulando un ciphertext `ML-KEM-768` producido por VELO con coincidencia exacta del secreto compartido de 32 bytes).
3. **Elevación Oficial a `VELO v0.5.0` (Compatibilidad ABI `VELO_ABI_V0_4`):**
   - Eleva la versión del workspace Rust y de la CLI `velo` a **`0.5.0`** manteniendo la compatibilidad aditiva **`VELO_ABI_V0_4` (`0x0000_0400`)** porque todos los módulos PQC (`std::sha3`, `std::crypto::aead`, `std::crypto::pqc`, `std::crypto::pqc_dsa`) son 100% VELO puro sin cambios disruptivos en la ABI.
4. **Benchmarks Reproducibles `v0.5.0` + Suite PQC:**
   - Actualiza `benchmarks/run_benchmarks.py` con **`benchmarks/pqc_suite/bench.velo`** (midiendo `ML-KEM-768`, `ChaCha20-Poly1305` y `ML-DSA-65` en VELO WASM vs VELO LLVM Nativo) y publica resultados frescos en `benchmarks/RESULTS.md` y `benchmarks/RESULTS.es.md` junto con toda la documentación bilingüe (`EN` + `ES`).

## 2. Criterios de Aceptación (`AT-32a..c`)

- `AT-32a`: Paridad bit-a-bit WASM vs LLVM Nativo (`O0`/`O1`) de `examples/pqc_financial_vault.velo` (tanto en modo *Default Deny* sin flags como con `--allow-fs <tmp> --allow-random -- <ruta_sobre>`), verificando persistencia real del sobre `VPQ\x01`, firma `ML-DSA-65`, verificación y exactitud decimal.
- `AT-32b`: Prueba de **interoperabilidad criptográfica en vivo VELO ↔ OpenSSL 3.6.2** (firma `ML-DSA-65` generada por VELO verificada por `openssl pkeyutl -verify`; ciphertext `ML-KEM-768` generado por VELO desencapsulado por `openssl pkeyutl -decap` produciendo el mismo secreto compartido de 32 bytes) + validación de `velo --version` y `velo doctor` reportando `velo 0.5.0` y `ABI v0.4.0 (0x00000400)`.
- `AT-32c`: `velo fmt --check` sobre `examples/pqc_financial_vault.velo` y `benchmarks/pqc_suite/bench.velo`, más `velo doc standard_library/core` cubriendo los **13 módulos** de la biblioteca estándar (`math`, `finance`, `text`, `hash`, `sha3`, `fs`, `io`, `env`, `process`, `crypto`, `aead`, `pqc`, `pqc_dsa`).
