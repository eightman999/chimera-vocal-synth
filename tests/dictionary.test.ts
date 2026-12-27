import { expect, test } from "bun:test";
import { gunzipSync } from "node:zlib";
import { readFileSync } from "node:fs";
import { initEngine, wasmModule } from "./harness.ts";
import { jsonCall, type ChimeraExports } from "../src/wasm/jsonCall.ts";
import { unpackDictionary } from "../src/wasm/dictionary.ts";
import { packDictionary } from "../tools/pack-dictionary.ts";
import type { Segment } from "../src/wasm/types.ts";

const bundled = gunzipSync(readFileSync(new URL("../public/data/cmudict.txt.gz", import.meta.url)));

test("web dictionary transport reproduces every byte, including order and stress", () => {
  const packed = packDictionary(bundled.toString());
  expect(bundled.equals(unpackDictionary(packed))).toBe(true);
  const text = "one\tW AH1 N\none\tW AH1 N\none's\tW AH1 N Z\nempty\t\nlast\tL";
  const padded = Buffer.concat([Buffer.from("offset"), packDictionary(text)]);
  expect(new TextDecoder().decode(unpackDictionary(padded.subarray(6)))).toBe(text);
});

test("reject broken column boundaries, impossible prefixes and truncated dictionaries", () => {
  const sample = packDictionary("oo\tUH1\noooh\tUH1");
  expect(() => unpackDictionary(sample.subarray(0, -1))).toThrow();
  const invalid = sample.slice();
  invalid[8] = 1;
  expect(() => unpackDictionary(invalid)).toThrow();
  const header = new DataView(sample.buffer, sample.byteOffset, sample.length);
  header.setUint32(4, 8, true);
  expect(() => unpackDictionary(sample)).toThrow();
});

test("the UTF-8 and JSON dictionary loaders share one index and keep it on invalid UTF-8", () => {
  const x = new WebAssembly.Instance(wasmModule, {}).exports as unknown as ChimeraExports;
  const load = x.chimera_load_english;
  if (typeof load !== "function") throw new Error("Missing dictionary loader");
  const read = (word: string) => jsonCall<Segment[]>(x, "g2pWord", { word, reduce: false });
  const text = "zulu\tZ UW1 L UW0\nfrø\tF R OW1\nzulu\tZ IY1";
  jsonCall(x, "g2pLoad", { text });
  const expected = ["frø", "zulu", "zulu's"].map(read);
  expect(expected[1].map((s) => s.ipa).join("")).toBe("zi");
  jsonCall(x, "g2pLoad", { text: "zulu\tB" });
  expect(read("zulu")).not.toEqual(expected[1]);
  const bytes = new TextEncoder().encode(text);
  const p = x.chimera_alloc(bytes.length);
  try {
    new Uint8Array(x.memory.buffer, p, bytes.length).set(bytes);
    expect(load(p, bytes.length)).toBe(0);
    new Uint8Array(x.memory.buffer, p, bytes.length).fill(0xff);
    expect(load(p, bytes.length)).toBe(1);
  } finally {
    x.chimera_free(p, bytes.length);
  }
  expect(["frø", "zulu", "zulu's"].map(read)).toEqual(expected);
});

test("concurrent loads share one request and a failed registration can be retried", async () => {
  await initEngine();
  const { EnglishG2P } = await import("../src/wasm/engine.ts");
  const original = globalThis.fetch;
  let requests = 0;
  let registrations = 0;
  class Retry extends EnglishG2P {
    override setDictionaryText(value: string | Uint8Array) {
      if (++registrations === 1) throw new Error("Registration failed");
      super.setDictionaryText(value);
    }
  }
  const g = new Retry();
  try {
    globalThis.fetch = Object.assign(async () => {
      requests++;
      return new Response(bundled.toString());
    }, { preconnect: original.preconnect });
    const first = g.load("/custom.txt.gz");
    expect(g.load()).toBe(first);
    await expect(first).rejects.toThrow("Registration failed");
    expect(g.loaded).toBe(false);
    await g.load("/custom.txt.gz");
    await g.load();
    expect(g.loaded).toBe(true);
    expect(requests).toBe(2);
    expect(registrations).toBe(2);
  } finally {
    globalThis.fetch = original;
  }
});
