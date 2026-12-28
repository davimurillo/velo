// Browser bridge for executing compiled VELO WebAssembly/WASI modules (`invoice.wasm`).
// Zero external dependencies; WASI Default-Deny shim exposes ONLY stdout/stderr capture + proc_exit.
// Works both over HTTP (`fetch` + `compileStreaming`) and directly via `file://` using `invoice.bundle.js`.

(() => {
  "use strict";

  const decoder = new TextDecoder("utf-8");

  let compiledVeloModule = null;

  function decodeBase64ToBytes(b64) {
    const bin = atob(b64);
    const bytes = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i++) {
      bytes[i] = bin.charCodeAt(i);
    }
    return bytes;
  }

  /**
   * Parses a decimal text input ("19.99") into exact integer scaled units without Float64.
   */
  function parseScaledInt(text, scaleDigits) {
    const clean = text.trim();
    const [intPart, fracRaw = ""] = clean.split(".");
    const fracPadded = fracRaw.padEnd(scaleDigits, "0").slice(0, scaleDigits);
    return BigInt(intPart + fracPadded);
  }

  /**
   * Instantiates the compiled VELO module with a minimal WASI Preview 1 shim
   * and invokes `calculate_invoice(unitCents, qty, taxBps, months, modeCode)`.
   */
  async function runVeloInvoice(unitCents, qty, taxBps, months, modeCode) {
    if (!compiledVeloModule) {
      throw new Error("El módulo WebAssembly de VELO aún no se cargó.");
    }

    let memory = null;
    let stdout = "";
    let stderr = "";

    const wasiImports = {
      wasi_snapshot_preview1: {
        fd_write(fd, iovsPtr, iovsLen, nwrittenPtr) {
          const view = new DataView(memory.buffer);
          let written = 0;
          for (let i = 0; i < iovsLen; i++) {
            const ptr = view.getUint32(iovsPtr + i * 8, true);
            const len = view.getUint32(iovsPtr + i * 8 + 4, true);
            const chunk = decoder.decode(new Uint8Array(memory.buffer, ptr, len));
            if (fd === 1) stdout += chunk;
            else stderr += chunk;
            written += len;
          }
          view.setUint32(nwrittenPtr, written, true);
          return 0;
        },
        proc_exit(code) {
          throw new Error(`VELO trap (AbiStatus=${code}): ${stderr.trim()}`);
        },
      },
    };

    const t0 = performance.now();
    const instance = await WebAssembly.instantiate(compiledVeloModule, wasiImports);
    memory = instance.exports.memory;
    instance.exports.calculate_invoice(unitCents, qty, taxBps, months, modeCode);
    const elapsedMs = performance.now() - t0;

    const lines = stdout.trim().split("\n");
    if (lines.length < 7) {
      throw new Error(`Salida inesperada de VELO: ${stdout}`);
    }

    return {
      subtotal: lines[0],
      tax: lines[1],
      total: lines[2],
      installment: lines[3],
      pen: lines[4],
      eur: lines[5],
      exactSum: lines[6],
      elapsedMs,
    };
  }

  // Accessible ARIA sync for :user-invalid (Modern Web Guidance pattern)
  function linkError(el, shown) {
    const errorId = el.dataset.error;
    if (!errorId) return;
    const ids = (el.getAttribute("aria-describedby") || "")
      .split(/\s+/)
      .filter((id) => id && id !== errorId);
    if (shown) ids.push(errorId);
    if (ids.length) el.setAttribute("aria-describedby", ids.join(" "));
    else el.removeAttribute("aria-describedby");
  }

  function syncFieldValidity(el, forceShow = false) {
    if (!el.matches?.("input")) return true;
    const invalid = forceShow ? !el.validity.valid : el.matches(":user-invalid");
    el.setAttribute("aria-invalid", invalid ? "true" : "false");
    linkError(el, invalid);
    return el.validity.valid;
  }

  async function loadVeloModuleAndSource(sourceEl) {
    const bundle = window.__VELO_INVOICE_BUNDLE__;
    const isFileProtocol = window.location.protocol === "file:";

    // Prefer HTTP fetch when served by a local/remote web server so recompiling invoice.wasm reflects immediately.
    if (!isFileProtocol) {
      fetch("./invoice.velo")
        .then((r) => (r.ok ? r.text() : ""))
        .then((txt) => {
          if (txt) sourceEl.textContent = txt;
          else if (bundle?.source) sourceEl.textContent = bundle.source;
        })
        .catch(() => {
          if (bundle?.source) sourceEl.textContent = bundle.source;
        });

      try {
        const resp = await fetch("./invoice.wasm");
        if (resp.ok) {
          if (WebAssembly.compileStreaming && resp.headers.get("content-type")?.includes("wasm")) {
            return { mod: await WebAssembly.compileStreaming(resp), mode: "HTTP streaming" };
          }
          const bytes = await resp.arrayBuffer();
          return { mod: await WebAssembly.compile(bytes), mode: "HTTP" };
        }
      } catch {
        // Fall back to embedded bundle below
      }
    }

    if (bundle?.source) {
      sourceEl.textContent = bundle.source;
    }
    if (bundle?.wasmBase64) {
      const bytes = decodeBase64ToBytes(bundle.wasmBase64);
      return { mod: await WebAssembly.compile(bytes), mode: "archivo local (file://)" };
    }

    throw new Error("No se encontró invoice.wasm ni invoice.bundle.js.");
  }

  async function init() {
    const statusEl = document.getElementById("wasm-status");
    const form = document.getElementById("invoice-form");
    const presetBtn = document.getElementById("preset-btn");
    const sourceEl = document.getElementById("velo-source");

    try {
      const { mod, mode } = await loadVeloModuleAndSource(sourceEl);
      compiledVeloModule = mod;
      statusEl.textContent = `Módulo VELO WebAssembly (invoice.wasm) listo ✓ [${mode}]`;
      statusEl.dataset.state = "ready";
    } catch (err) {
      statusEl.textContent = `Error cargando invoice.wasm: ${err.message}`;
      statusEl.dataset.state = "error";
      return;
    }

    // Initialize aria-invalid="false" on inputs
    form.querySelectorAll("input").forEach((el) => el.setAttribute("aria-invalid", "false"));
    form.addEventListener("blur", (e) => syncFieldValidity(e.target), true);
    form.addEventListener("input", (e) => {
      if (e.target.getAttribute("aria-invalid") === "true") {
        syncFieldValidity(e.target, true);
      }
    });

    async function computeAndRender() {
      const inputs = [...form.querySelectorAll("input")];
      let firstInvalid = null;
      for (const input of inputs) {
        if (!syncFieldValidity(input, true) && !firstInvalid) {
          firstInvalid = input;
        }
      }
      if (firstInvalid) {
        firstInvalid.focus();
        return;
      }

      const unitCents = parseScaledInt(document.getElementById("unit-price").value, 2);
      const qty = BigInt(document.getElementById("quantity").value.trim());
      const taxBps = parseScaledInt(document.getElementById("tax-rate").value, 2);
      const months = BigInt(document.getElementById("months").value.trim());
      const modeCode = BigInt(document.getElementById("rounding-mode").value);

      try {
        const res = await runVeloInvoice(unitCents, qty, taxBps, months, modeCode);
        document.getElementById("out-subtotal").textContent = `$ ${res.subtotal}`;
        document.getElementById("out-tax").textContent = `$ ${res.tax}`;
        document.getElementById("out-total").textContent = `$ ${res.total}`;
        document.getElementById("out-installment").textContent = `$ ${res.installment} / mes`;
        document.getElementById("out-pen").textContent = `S/ ${res.pen}`;
        document.getElementById("out-eur").textContent = `€ ${res.eur}`;
        document.getElementById("out-velo-sum").textContent = res.exactSum;
        document.getElementById("out-js-sum").textContent = String(0.1 + 0.2);
        document.getElementById("out-timing").textContent = `${res.elapsedMs.toFixed(2)} ms`;
      } catch (err) {
        statusEl.textContent = err.message;
        statusEl.dataset.state = "error";
      }
    }

    form.addEventListener("submit", (e) => {
      e.preventDefault();
      computeAndRender();
    });

    document.getElementById("rounding-mode").addEventListener("change", () => {
      computeAndRender();
    });

    presetBtn.addEventListener("click", () => {
      document.getElementById("unit-price").value = "0.10";
      document.getElementById("quantity").value = "3";
      document.getElementById("tax-rate").value = "0.00";
      document.getElementById("months").value = "3";
      document.getElementById("rounding-mode").value = "1";
      computeAndRender();
    });

    // Initial calculation on load
    computeAndRender();
  }

  init();
})();
