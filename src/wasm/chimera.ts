/**
 * The CHIMERA engine (Rust, compiled to wasm) on the main thread: one compiled module, shared
 * with the AudioWorklet (which instantiates its own copy), and a synchronous JSON call interface
 * for everything that is not real time (planning, G2P, geometry, catalogues).
 * `initChimera()` must resolve before anything calls into the engine (main.tsx awaits it).
 */
import { jsonCall, type ChimeraExports } from "./jsonCall.ts";
export type { ChimeraExports } from "./jsonCall.ts";

let module: WebAssembly.Module | null = null;
let exports: ChimeraExports | null = null;
let loading: Promise<void> | null = null;

/** Compile and instantiate the engine (once). `source`: the wasm bytes or a URL (default: the bundled build). */
export function initChimera(source?: BufferSource | string): Promise<void> {
  if (loading) return loading;
  loading = (async () => {
    let mod: WebAssembly.Module;
    if (source && typeof source !== "string") mod = await WebAssembly.compile(source);
    else {
      const url = source ?? (await import("./chimera.wasm?url")).default;
      const res = await fetch(url);
      if (!res.ok) throw new Error(`engine: ${url}: HTTP ${res.status}`);
      mod = await WebAssembly.compile(await res.arrayBuffer());
    }
    if (WebAssembly.Module.imports(mod).length) throw new Error("engine: the wasm module must not have imports");
    exports = (await WebAssembly.instantiate(mod, {})).exports as unknown as ChimeraExports;
    module = mod;
  })();
  loading.catch(() => (loading = null)); // a failed load may be retried
  return loading;
}

export function chimeraReady(): boolean {
  return exports !== null;
}

/** The compiled module, for the AudioWorklet's own instance. */
export function chimeraModule(): WebAssembly.Module {
  if (!module) throw new Error("engine not loaded (await initChimera())");
  return module;
}

function x(): ChimeraExports {
  if (!exports) throw new Error("engine not loaded (await initChimera())");
  return exports;
}

/** A dictionary is much larger than a planning request. Pass it as one
 * UTF-8 buffer, keeping the JSON call for previously built engines. */
export function loadEnglishDictionary(data: string | Uint8Array): void {
  const e = x();
  const load = e.chimera_load_english;
  if (typeof load !== "function") {
    const text = typeof data === "string" ? data : new TextDecoder().decode(data);
    jsonCall(e, "g2pLoad", { text });
    return;
  }
  const bytes = typeof data === "string" ? new TextEncoder().encode(data) : data;
  const p = e.chimera_alloc(bytes.length);
  try {
    new Uint8Array(e.memory.buffer, p, bytes.length).set(bytes);
    if (load(p, bytes.length) !== 0) throw new Error("Invalid dictionary encoding");
  } finally {
    e.chimera_free(p, bytes.length);
  }
}

/** The main thread's instance. A fitting worker owns a separate instance. */
export function call<T>(fn: string, args: Record<string, unknown> = {}): T {
  return jsonCall<T>(x(), fn, args);
}
