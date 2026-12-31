#!/usr/bin/env python3
"""
Reproducible benchmark runner for VELO (v0.7.0 baseline, v0.8.0-dev) vs C, Rust, Node.js, Bun, Python,
plus optional auto-detection for Blood (anomalyco/blood) and Rattle (anthropics/rattle).

Measures:
- Wall-clock execution time (1 warmup + 11 timed runs: median, min, max in ms). The rows of one
  table run interleaved, round by round, so background load affects every implementation alike.
- Exact output verification across every language (fails fast on any mismatch)
- VELO compile time and generated .wasm / native binary size
"""

import os
import platform
import shutil
import statistics
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BENCH_DIR = ROOT / "benchmarks"
OUT_DIR = Path("/tmp/velo_bench_bin")
OUT_DIR.mkdir(parents=True, exist_ok=True)


def find_tool(name: str, extra_candidates=()) -> str:
    found = shutil.which(name)
    if found:
        return found
    for cand in extra_candidates:
        p = Path(cand)
        if p.is_file() and os.access(p, os.X_OK):
            return str(p)
    return name


def find_optional_tool(name: str, extra_candidates=()):
    found = shutil.which(name)
    if found:
        return found
    for cand in extra_candidates:
        p = Path(cand)
        if p.is_file() and os.access(p, os.X_OK):
            return str(p)
    return None


HOME = Path.home()
NVM_NODES = sorted(
    (HOME / ".nvm/versions/node").glob("*/bin/node"),
    reverse=True,
)

VELO = ROOT / "target/release/velo"
CARGO = find_tool("cargo", [HOME / ".cargo/bin/cargo"])
RUSTC = find_tool("rustc", [HOME / ".cargo/bin/rustc"])
CLANG = find_tool("clang", ["/usr/bin/clang", "/opt/homebrew/opt/llvm/bin/clang"])
WASMTIME = find_tool("wasmtime", ["/opt/homebrew/bin/wasmtime", "/usr/local/bin/wasmtime"])
NODE = find_tool("node", [*NVM_NODES, "/opt/homebrew/bin/node", "/usr/local/bin/node"])
BUN = find_tool("bun", [HOME / ".bun/bin/bun", "/opt/homebrew/bin/bun"])
BLOOD = find_optional_tool("blood", [HOME / ".blood/bin/blood"])
RATTLE = find_optional_tool("rattle", ["/usr/local/bin/rattle"])
PYTHON = sys.executable


def find_openssl_prefix():
    """OpenSSL >= 3.5 prefix with a static libcrypto (ML-KEM / ML-DSA), for the Benchmark 4 C reference."""
    cands = [os.environ.get("OPENSSL_PREFIX", "")]
    cands += [f"/opt/homebrew/opt/openssl@3.{v}" for v in range(9, 4, -1)]
    cands += ["/opt/homebrew/opt/openssl@3", "/usr/local/opt/openssl@3", "/usr/local", "/usr"]
    for c in cands:
        if not c:
            continue
        pre = Path(c)
        hdr = pre / "include/openssl/core_names.h"
        lib = next((l for l in (pre / "lib/libcrypto.a", pre / "lib64/libcrypto.a") if l.exists()), None)
        if lib and hdr.exists() and "OSSL_PKEY_PARAM_ML_KEM_SEED" in hdr.read_text(errors="ignore"):
            return pre, lib
    return None


OPENSSL = find_openssl_prefix()

WARMUP = 1
RUNS = 11
VER = "v0.8.0-dev"

# Scaled Decimal workloads (Benchmarks 2b/3b): large enough that process start-up no longer
# dominates, so the per-operation cost of the exact Decimal engine is visible.
LEDGER_SCALED_N = 5_000_000
ROUND_SCALED_N = 2_000_000


def scaled_copy(src: Path, dst: Path, old: str, new: str) -> Path:
    text = src.read_text()
    if old not in text:
        raise RuntimeError(f"scaled_copy: {old!r} not found in {src}")
    dst.write_text(text.replace(old, new))
    return dst


def python_expected(bench: Path, func: str, n: int) -> str:
    code = f"import runpy; m = runpy.run_path({str(bench)!r}); print(m[{func!r}]({n}))"
    return run_cmd([PYTHON, "-c", code])


def run_cmd(cmd, capture=True):
    res = subprocess.run(cmd, capture_output=capture, text=True)
    if res.returncode != 0:
        raise RuntimeError(
            f"Command failed ({res.returncode}): {' '.join(map(str, cmd))}\n"
            f"stdout: {res.stdout}\nstderr: {res.stderr}"
        )
    return res.stdout.strip()


def bench_command(label, cmd, expected_output):
    """Describes one measured row; `run_interleaved` (called by `print_table`) executes it."""
    return {"label": label, "cmd": cmd, "expected": expected_output}


def _timed_run(row):
    t0 = time.perf_counter()
    out = run_cmd(row["cmd"])
    dt_ms = (time.perf_counter() - t0) * 1000.0
    if out != row["expected"]:
        raise AssertionError(
            f"[{row['label']}] OUTPUT MISMATCH: got {out!r}, expected {row['expected']!r}"
        )
    return dt_ms


def run_interleaved(rows):
    """Warmup + exactness check for every row, then `RUNS` rounds that time each row once per
    round. Interleaving spreads background load evenly across the compared implementations."""
    pending = [r for r in rows if "median_ms" not in r]
    for _ in range(WARMUP):
        for r in pending:
            _timed_run(r)
    for r in pending:
        r["samples"] = []
    for _ in range(RUNS):
        for r in pending:
            r["samples"].append(_timed_run(r))
    for r in pending:
        r["median_ms"] = statistics.median(r["samples"])
        r["min_ms"] = min(r["samples"])
        r["max_ms"] = max(r["samples"])
    return rows


def compile_velo(src: Path, dst: Path):
    t0 = time.perf_counter()
    run_cmd([str(VELO), "build", str(src), "-o", str(dst)])
    compile_ms = (time.perf_counter() - t0) * 1000.0
    size_bytes = dst.stat().st_size
    return compile_ms, size_bytes


def compile_velo_native(src: Path, dst: Path):
    t0 = time.perf_counter()
    run_cmd([str(VELO), "build", "--target", "native", str(src), "-o", str(dst)])
    compile_ms = (time.perf_counter() - t0) * 1000.0
    size_bytes = dst.stat().st_size
    return compile_ms, size_bytes


def print_table(title, rows):
    run_interleaved(rows)
    print(f"\n### {title}")
    print(f"| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo al más rápido |")
    print(f"|---|---:|---:|---:|---:|")
    fastest = min(r["median_ms"] for r in rows)
    for r in sorted(rows, key=lambda x: x["median_ms"]):
        ratio = r["median_ms"] / fastest if fastest > 0 else 1.0
        print(
            f"| {r['label']} | {r['median_ms']:.2f} | {r['min_ms']:.2f} | "
            f"{r['max_ms']:.2f} | {ratio:.2f}x |"
        )


def main():
    print(f"Host: {platform.machine()} / {platform.platform()}")
    print(f"Warmup: {WARMUP}, Timed runs: {RUNS}")

    # Build release artifacts first
    print("\nBuilding release binaries...")
    run_cmd([CARGO, "build", "--release", "--bin", "velo"])
    run_cmd([CARGO, "build", "--release", "-p", "velo-rt-ffi"])
    run_cmd([CARGO, "build", "--release", "-p", "velo-rt-decimal", "--examples"])

    # Compile C and Rust benchmarks
    int_c_bin = OUT_DIR / "int_c"
    int_rs_bin = OUT_DIR / "int_rs"
    dec_c_bin = OUT_DIR / "dec_c"
    run_cmd([CLANG, "-O3", str(BENCH_DIR / "int_loop/bench.c"), "-o", str(int_c_bin)])
    run_cmd([RUSTC, "-O", str(BENCH_DIR / "int_loop/bench.rs"), "-o", str(int_rs_bin)])
    run_cmd([CLANG, "-O3", str(BENCH_DIR / "decimal_ledger/bench.c"), "-o", str(dec_c_bin)])
    dec_rs_bin = OUT_DIR / "dec_rs"
    round_c_bin = OUT_DIR / "round_c"
    round_rs_bin = OUT_DIR / "round_rs"
    run_cmd([RUSTC, "-O", str(BENCH_DIR / "decimal_ledger/bench.rs"), "-o", str(dec_rs_bin)])
    run_cmd([CLANG, "-O3", str(BENCH_DIR / "decimal_rounding/bench.c"), "-o", str(round_c_bin)])
    run_cmd([RUSTC, "-O", str(BENCH_DIR / "decimal_rounding/bench.rs"), "-o", str(round_rs_bin)])

    # Compile VELO benchmarks to standalone WASM AND LLVM Native arm64 Mach-O
    int_wasm = OUT_DIR / "int_loop.wasm"
    ledger_wasm = OUT_DIR / "decimal_ledger.wasm"
    round_wasm = OUT_DIR / "decimal_rounding.wasm"
    pqc_wasm = OUT_DIR / "pqc_suite.wasm"
    int_native = OUT_DIR / "int_loop_velo_native"
    ledger_native = OUT_DIR / "decimal_ledger_velo_native"
    round_native = OUT_DIR / "decimal_rounding_velo_native"
    pqc_native = OUT_DIR / "pqc_suite_velo_native"

    c1_ms, s1 = compile_velo(BENCH_DIR / "int_loop/bench.velo", int_wasm)
    c2_ms, s2 = compile_velo(BENCH_DIR / "decimal_ledger/bench.velo", ledger_wasm)
    c3_ms, s3 = compile_velo(BENCH_DIR / "decimal_rounding/bench.velo", round_wasm)
    c4_ms, s4 = compile_velo(BENCH_DIR / "pqc_suite/bench.velo", pqc_wasm)
    n1_ms, ns1 = compile_velo_native(BENCH_DIR / "int_loop/bench.velo", int_native)
    n2_ms, ns2 = compile_velo_native(BENCH_DIR / "decimal_ledger/bench.velo", ledger_native)
    n3_ms, ns3 = compile_velo_native(BENCH_DIR / "decimal_rounding/bench.velo", round_native)
    n4_ms, ns4 = compile_velo_native(BENCH_DIR / "pqc_suite/bench.velo", pqc_native)
    print(f"\nVELO compile times & binary sizes:")
    print(f"  int_loop.velo:         WASM {c1_ms:.2f} ms ({s1} B) | LLVM Native {n1_ms:.2f} ms ({ns1} B)")
    print(f"  decimal_ledger.velo:   WASM {c2_ms:.2f} ms ({s2} B) | LLVM Native {n2_ms:.2f} ms ({ns2} B)")
    print(f"  decimal_rounding.velo: WASM {c3_ms:.2f} ms ({s3} B) | LLVM Native {n3_ms:.2f} ms ({ns3} B)")
    print(f"  pqc_suite.velo:        WASM {c4_ms:.2f} ms ({s4} B) | LLVM Native {n4_ms:.2f} ms ({ns4} B)")

    # Measure bare Wasmtime startup overhead on hello.velo
    hello_wasm = OUT_DIR / "hello.wasm"
    compile_velo(ROOT / "examples/hello.velo", hello_wasm)
    wasm_startup = run_interleaved([bench_command("Wasmtime startup (hello.wasm)", [WASMTIME, "run", str(hello_wasm)], "Hello from VELO")])[0]
    print(f"  wasmtime startup overhead (median): {wasm_startup['median_ms']:.2f} ms")

    # Optional toolchains: Blood (`anomalyco/blood`) and Rattle (`anthropics/rattle`)
    external_status = []
    int_blood_bin = None
    dec_blood_bin = None
    if BLOOD:
        try:
            b1 = OUT_DIR / "int_blood"
            b2 = OUT_DIR / "dec_blood"
            run_cmd([BLOOD, "build", "--release", str(BENCH_DIR / "int_loop/bench.blood"), "-o", str(b1)])
            run_cmd([BLOOD, "build", "--release", str(BENCH_DIR / "decimal_ledger/bench.blood"), "-o", str(b2)])
            int_blood_bin = b1
            dec_blood_bin = b2
            external_status.append(("Blood (anomalyco/blood)", f"Installed at {BLOOD} — measured"))
        except Exception as exc:
            external_status.append(("Blood (anomalyco/blood)", f"Found at {BLOOD}, build skipped: {exc}"))
    else:
        external_status.append((
            "Blood (anomalyco/blood)",
            "N/A (not installed on host; fixtures benchmarks/*/bench.blood ready — macOS arm64 & Linux supported)",
        ))

    int_rattle_bin = None
    dec_rattle_bin = None
    is_linux_x64 = platform.system() == "Linux" and platform.machine() in ("x86_64", "AMD64")
    if RATTLE and is_linux_x64:
        try:
            r1 = OUT_DIR / "int_rattle"
            r2 = OUT_DIR / "dec_rattle"
            run_cmd([RATTLE, "build", str(BENCH_DIR / "int_loop/bench.rt"), "-o", str(r1)])
            run_cmd([RATTLE, "build", str(BENCH_DIR / "decimal_ledger/bench.rt"), "-o", str(r2)])
            int_rattle_bin = r1
            dec_rattle_bin = r2
            external_status.append(("Rattle (anthropics/rattle)", f"Installed at {RATTLE} — measured"))
        except Exception as exc:
            external_status.append(("Rattle (anthropics/rattle)", f"Found at {RATTLE}, build skipped: {exc}"))
    else:
        external_status.append((
            "Rattle (anthropics/rattle)",
            f"N/A (requires Linux x86-64 AVX2 + Bazelisk 4-6h bootstrap; host={platform.system()} {platform.machine()})",
        ))

    # -------------------------------------------------------------------------
    # Benchmark 1: Integer LCG loop (20,000,000 iterations)
    # -------------------------------------------------------------------------
    expected_int = run_cmd([str(int_c_bin)])
    print(f"\n[Benchmark 1] Expected exact output: {expected_int}")
    b1_rows = [
        bench_command("C (Apple clang -O3)", [str(int_c_bin)], expected_int),
        bench_command("Rust (rustc -O)", [str(int_rs_bin)], expected_int),
        bench_command(f"VELO {VER} (LLVM Nativo --target native)", [str(int_native)], expected_int),
        bench_command(f"VELO {VER} (WASM/WASI + Wasmtime)", [WASMTIME, "run", str(int_wasm)], expected_int),
        bench_command("Node.js v24 (V8 JIT)", [NODE, str(BENCH_DIR / "int_loop/bench.js")], expected_int),
        bench_command("Bun 1.4.4 (JSC JIT)", [BUN, str(BENCH_DIR / "int_loop/bench.js")], expected_int),
        bench_command("Python 3.12 (CPython)", [PYTHON, str(BENCH_DIR / "int_loop/bench.py")], expected_int),
    ]
    if int_blood_bin:
        b1_rows.append(bench_command("Blood (anomalyco/blood --release)", [str(int_blood_bin)], expected_int))
    if int_rattle_bin:
        b1_rows.append(bench_command("Rattle (anthropics/rattle)", [str(int_rattle_bin)], expected_int))
    print_table("Benchmark 1 — Bucle entero i64 (20,000,000 iteraciones)", b1_rows)

    # -------------------------------------------------------------------------
    # Benchmark 2: Exact Financial Decimal Ledger (50,000 transactions)
    # -------------------------------------------------------------------------
    expected_ledger = run_cmd([PYTHON, str(BENCH_DIR / "decimal_ledger/bench.py")])
    print(f"\n[Benchmark 2] Expected exact output: {expected_ledger}")
    b2_rows = [
        bench_command("C (-O3, __int128 escala fija manual)", [str(dec_c_bin)], expected_ledger),
        bench_command("Rust (rustc -O, i128 escala fija manual)", [str(dec_rs_bin)], expected_ledger),
        bench_command(f"VELO {VER} (LLVM Nativo --target native)", [str(ledger_native)], expected_ledger),
        bench_command(f"VELO {VER} (WASM/WASI, Decimal nativo 128b)", [WASMTIME, "run", str(ledger_wasm)], expected_ledger),
        bench_command("Bun 1.4.4 (BigInt escala fija manual)", [BUN, str(BENCH_DIR / "decimal_ledger/bench.js")], expected_ledger),
        bench_command("Python 3.12 (decimal.Decimal C libmpdec)", [PYTHON, str(BENCH_DIR / "decimal_ledger/bench.py")], expected_ledger),
        bench_command("Node.js v24 (BigInt escala fija manual)", [NODE, str(BENCH_DIR / "decimal_ledger/bench.js")], expected_ledger),
    ]
    if dec_blood_bin:
        b2_rows.append(bench_command("Blood (anomalyco/blood i128 escala fija)", [str(dec_blood_bin)], expected_ledger))
    if dec_rattle_bin:
        b2_rows.append(bench_command("Rattle (anthropics/rattle i128 escala fija)", [str(dec_rattle_bin)], expected_ledger))
    print_table("Benchmark 2 — Contabilidad Decimal Financiera Exacta (50,000 tx)", b2_rows)

    # -------------------------------------------------------------------------
    # Benchmark 3: Exact Division + Banker's Rounding HALF_EVEN (20,000 ops)
    # -------------------------------------------------------------------------
    expected_round = run_cmd([PYTHON, str(BENCH_DIR / "decimal_rounding/bench.py")])
    print(f"\n[Benchmark 3] Expected exact output: {expected_round}")
    b3_rows = [
        bench_command("C (-O3, __int128 HALF_EVEN manual)", [str(round_c_bin)], expected_round),
        bench_command("Rust (rustc -O, i128 HALF_EVEN manual)", [str(round_rs_bin)], expected_round),
        bench_command(f"VELO {VER} (LLVM Nativo --target native)", [str(round_native)], expected_round),
        bench_command(f"VELO {VER} (WASM/WASI, div_round HALF_EVEN)", [WASMTIME, "run", str(round_wasm)], expected_round),
        bench_command("Bun 1.4.4 (BigInt HALF_EVEN manual)", [BUN, str(BENCH_DIR / "decimal_rounding/bench.js")], expected_round),
        bench_command("Python 3.12 (decimal.Decimal ROUND_HALF_EVEN)", [PYTHON, str(BENCH_DIR / "decimal_rounding/bench.py")], expected_round),
        bench_command("Node.js v24 (BigInt HALF_EVEN manual)", [NODE, str(BENCH_DIR / "decimal_rounding/bench.js")], expected_round),
    ]
    print_table("Benchmark 3 — División Exacta / 3 con Redondeo Bancario HALF_EVEN (20,000 cuotas)", b3_rows)

    # -------------------------------------------------------------------------
    # Benchmarks 2b / 3b: the same Decimal workloads scaled up (compiled languages only)
    # -------------------------------------------------------------------------
    n_l = LEDGER_SCALED_N
    n_r = ROUND_SCALED_N
    lsv = scaled_copy(BENCH_DIR / "decimal_ledger/bench.velo", OUT_DIR / "ledger_scaled.velo", "run_ledger(50000)", f"run_ledger({n_l})")
    lsc = scaled_copy(BENCH_DIR / "decimal_ledger/bench.c", OUT_DIR / "ledger_scaled.c", "n = 50000", f"n = {n_l}")
    lsr = scaled_copy(BENCH_DIR / "decimal_ledger/bench.rs", OUT_DIR / "ledger_scaled.rs", "black_box(50_000i64)", f"black_box({n_l}i64)")
    rsv = scaled_copy(BENCH_DIR / "decimal_rounding/bench.velo", OUT_DIR / "round_scaled.velo", "run_installments(20000)", f"run_installments({n_r})")
    rsc = scaled_copy(BENCH_DIR / "decimal_rounding/bench.c", OUT_DIR / "round_scaled.c", "n = 20000", f"n = {n_r}")
    rsr = scaled_copy(BENCH_DIR / "decimal_rounding/bench.rs", OUT_DIR / "round_scaled.rs", "black_box(20_000i64)", f"black_box({n_r}i64)")
    run_cmd([CLANG, "-O3", str(lsc), "-o", str(OUT_DIR / "ledger_scaled_c")])
    run_cmd([RUSTC, "-O", str(lsr), "-o", str(OUT_DIR / "ledger_scaled_rs")])
    run_cmd([CLANG, "-O3", str(rsc), "-o", str(OUT_DIR / "round_scaled_c")])
    run_cmd([RUSTC, "-O", str(rsr), "-o", str(OUT_DIR / "round_scaled_rs")])
    compile_velo_native(lsv, OUT_DIR / "ledger_scaled_velo_native")
    compile_velo(lsv, OUT_DIR / "ledger_scaled.wasm")
    compile_velo_native(rsv, OUT_DIR / "round_scaled_velo_native")
    compile_velo(rsv, OUT_DIR / "round_scaled.wasm")
    exp_ls = python_expected(BENCH_DIR / "decimal_ledger/bench.py", "run_ledger", n_l)
    exp_rs = python_expected(BENCH_DIR / "decimal_rounding/bench.py", "run_installments", n_r)
    b2b_rows = [
        bench_command("C (-O3, __int128 escala fija manual)", [str(OUT_DIR / "ledger_scaled_c")], exp_ls),
        bench_command("Rust (rustc -O, i128 escala fija manual)", [str(OUT_DIR / "ledger_scaled_rs")], exp_ls),
        bench_command(f"VELO {VER} (LLVM Nativo --target native)", [str(OUT_DIR / "ledger_scaled_velo_native")], exp_ls),
        bench_command(f"VELO {VER} (WASM/WASI + Wasmtime)", [WASMTIME, "run", str(OUT_DIR / "ledger_scaled.wasm")], exp_ls),
    ]
    print_table(f"Benchmark 2b — Contabilidad Decimal escalada ({n_l:,} tx)", b2b_rows)
    b3b_rows = [
        bench_command("C (-O3, __int128 HALF_EVEN manual)", [str(OUT_DIR / "round_scaled_c")], exp_rs),
        bench_command("Rust (rustc -O, i128 HALF_EVEN manual)", [str(OUT_DIR / "round_scaled_rs")], exp_rs),
        bench_command(f"VELO {VER} (LLVM Nativo --target native)", [str(OUT_DIR / "round_scaled_velo_native")], exp_rs),
        bench_command(f"VELO {VER} (WASM/WASI + Wasmtime)", [WASMTIME, "run", str(OUT_DIR / "round_scaled.wasm")], exp_rs),
    ]
    print_table(f"Benchmark 3b — Redondeo HALF_EVEN escalado ({n_r:,} cuotas)", b3b_rows)

    # -------------------------------------------------------------------------
    # Benchmark 4: Pure-VELO Post-Quantum Suite (ML-KEM-768 + ChaCha20-Poly1305 + ML-DSA-65)
    # -------------------------------------------------------------------------
    expected_pqc = run_cmd([str(pqc_native)])
    print(f"\n[Benchmark 4] Expected exact SHA3-256 checksum: {expected_pqc}")
    b4_rows = [
        bench_command(f"VELO {VER} Puro (LLVM Nativo --target native)", [str(pqc_native)], expected_pqc),
        bench_command(f"VELO {VER} Puro (WASM/WASI + Wasmtime)", [WASMTIME, "run", str(pqc_wasm)], expected_pqc),
    ]
    # C reference (VELO-SPEC-039): same deterministic suite on OpenSSL >= 3.5, statically linked.
    if OPENSSL:
        ossl_pre, ossl_lib = OPENSSL
        pqc_c_bin = OUT_DIR / "pqc_openssl_c"
        run_cmd([CLANG, "-O3", str(BENCH_DIR / "pqc_suite/bench_openssl.c"), "-I", str(ossl_pre / "include"),
                 str(ossl_lib), "-o", str(pqc_c_bin)])
        ossl_ver = run_cmd([str(ossl_pre / "bin/openssl"), "version"]).split()[1] if (ossl_pre / "bin/openssl").exists() else "3.5+"
        b4_rows.append(bench_command(f"C (-O3, OpenSSL {ossl_ver} libcrypto estática)", [str(pqc_c_bin)], expected_pqc))
    else:
        print("[Benchmark 4] C reference skipped: no OpenSSL >= 3.5 with static libcrypto (set OPENSSL_PREFIX)")
    print_table("Benchmark 4 — Suite Poscuántica en VELO Puro (ML-KEM-768 + AEAD 1KB + ML-DSA-65)", b4_rows)

    # -------------------------------------------------------------------------
    # Benchmark 5: VELO Self-Hosting Compiler `veloc` Stage 1 (WASM vs LLVM Native)
    # -------------------------------------------------------------------------
    veloc_wasm = OUT_DIR / "veloc_stage1.wasm"
    veloc_native = OUT_DIR / "veloc_stage1_native"
    veloc_wasm_c, veloc_wasm_sz = compile_velo(ROOT / "veloc/src/main.velo", veloc_wasm)
    veloc_nat_c, veloc_nat_sz = compile_velo_native(ROOT / "veloc/src/main.velo", veloc_native)
    print(f"Compile veloc (WASM -> {veloc_wasm_sz} B) in {veloc_wasm_c:.1f} ms | (LLVM Native -> {veloc_nat_sz} B) in {veloc_nat_c:.1f} ms")

    sample_rel = "benchmarks/veloc_self_parse/bench_sample.velo"
    expected_sample = run_cmd([str(veloc_native), "check", sample_rel])
    assert '"ok":true' in expected_sample and '"error_count":0' in expected_sample, expected_sample
    b5a_rows = [
        bench_command(f"veloc {VER} (LLVM Nativo --target native) check sample", [str(veloc_native), "check", sample_rel], expected_sample),
        bench_command(f"veloc {VER} (WASM/WASI + Wasmtime) check sample", [WASMTIME, "run", "--dir=.", str(veloc_wasm), "check", sample_rel], expected_sample),
    ]
    print_table("Benchmark 5a — Compilador Self-Hosting veloc (check bench_sample.velo)", b5a_rows)

    self_rel = "veloc/src/checker.velo"
    expected_self = run_cmd([str(veloc_native), "check", self_rel])
    assert '"ok":true' in expected_self and '"error_count":0' in expected_self, expected_self
    b5b_rows = [
        bench_command(f"veloc {VER} (LLVM Nativo --target native) check checker.velo", [str(veloc_native), "check", self_rel], expected_self),
        bench_command(f"veloc {VER} (WASM/WASI + Wasmtime) check checker.velo", [WASMTIME, "run", "--dir=.", str(veloc_wasm), "check", self_rel], expected_self),
    ]
    print_table("Benchmark 5b — Auto-verificación veloc sobre sí mismo (check veloc/src/checker.velo — 7,295 exprs)", b5b_rows)

    # -------------------------------------------------------------------------
    # Benchmark 6: Self-hosting bootstrap — compiling `veloc/src/main.velo` itself
    #   Stage 0 (Rust `velo build`) vs `veloc` (WASM/WASI + Wasmtime) vs `veloc` (LLVM Native)
    #   Verifies the bit-for-bit fixed point veloc2.wasm == veloc3.wasm == veloc_native output.
    # -------------------------------------------------------------------------
    print("\n[Benchmark 6] Self-hosting bootstrap (veloc compiling veloc/src/main.velo)")
    main_rel = "veloc/src/main.velo"
    stage0_out = OUT_DIR / "veloc_stage0_b6.wasm"
    veloc2 = OUT_DIR / "veloc2.wasm"
    veloc3 = OUT_DIR / "veloc3.wasm"
    veloc_n_out = OUT_DIR / "veloc_native_b6.wasm"
    out_dir_flag = f"--dir={OUT_DIR}"

    # veloc1 (built by Stage 0 above as `veloc_wasm`) -> veloc2 -> veloc3
    run_cmd([WASMTIME, "run", "--dir=.", out_dir_flag, str(veloc_wasm), "build", main_rel, "-o", str(veloc2)])
    run_cmd([WASMTIME, "run", "--dir=.", out_dir_flag, str(veloc2), "build", main_rel, "-o", str(veloc3)])
    run_cmd([str(veloc_native), "build", main_rel, "-o", str(veloc_n_out)])
    v2, v3, vn = veloc2.read_bytes(), veloc3.read_bytes(), veloc_n_out.read_bytes()
    if not (v2 == v3 == vn):
        raise AssertionError("Fixed point broken: veloc2.wasm, veloc3.wasm and veloc_native output differ")
    print(
        f"Fixed point OK: veloc2.wasm == veloc3.wasm == veloc_native output ({len(v2)} B); "
        f"Stage 0 veloc1.wasm = {veloc_wasm.stat().st_size} B"
    )

    expected_stage0 = run_cmd([str(VELO), "build", main_rel, "-o", str(stage0_out)])
    expected_v2 = run_cmd([WASMTIME, "run", "--dir=.", out_dir_flag, str(veloc2), "build", main_rel, "-o", str(veloc3)])
    expected_vn = run_cmd([str(veloc_native), "build", main_rel, "-o", str(veloc_n_out)])
    b6_rows = [
        bench_command("Stage 0 (Rust `velo build`) -> veloc1.wasm", [str(VELO), "build", main_rel, "-o", str(stage0_out)], expected_stage0),
        bench_command(f"veloc {VER} (WASM/WASI + Wasmtime) -> veloc3.wasm", [WASMTIME, "run", "--dir=.", out_dir_flag, str(veloc2), "build", main_rel, "-o", str(veloc3)], expected_v2),
        bench_command(f"veloc {VER} (LLVM Nativo --target native) -> .wasm", [str(veloc_native), "build", main_rel, "-o", str(veloc_n_out)], expected_vn),
    ]
    print_table("Benchmark 6 — Bootstrap self-hosting: compilar veloc/src/main.velo a .wasm", b6_rows)

    print("\n### External Languages Host Availability (`Blood` & `Rattle`)")
    for label, status in external_status:
        print(f"  - {label}: {status}")


if __name__ == "__main__":
    main()
