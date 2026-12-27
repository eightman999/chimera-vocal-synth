import { expect, test } from "bun:test";
import { FIT_MECHANICS, foldMechanics, fittedMechanics, readVoiceSettings, voiceSettings } from "../src/ui/voiceSettings.ts";
import { LAYOUT_VERSION, SOURCE_KEYS, setSource, type EngineExports } from "../src/wasm/wire.ts";

const custom = { upperMass: 0.97, foldCoupling: 1.04, foldDamping: 1.12, restGap: 0.83 };

test("four-dial files keep their settings with symmetric folds, and a manual offset travels even when off", async () => {
  const data = await Bun.file(new URL("../crates/chimera-cli/tests/voice-settings.json", import.meta.url)).json();
  const read = (tissue: number, foldAsymmetry?: unknown) => readVoiceSettings(JSON.stringify({
    ...data, voice: undefined, source: { ...data.source, ...custom, tissue, foldAsymmetry },
  }));
  for (const tissue of [0, 1]) {
    expect(foldMechanics(read(tissue).source)).toEqual({ ...custom, foldAsymmetry: 0 });
    for (const offset of [0, 0.07, 0.12]) {
      const input = read(tissue, offset);
      const saved = voiceSettings({ ...input, ...input.source });
      expect(saved.source).toMatchObject({ ...custom, tissue, foldAsymmetry: offset });
      expect(readVoiceSettings(JSON.stringify(saved))).toEqual(input);
    }
    for (const bad of [-0.001, 0.121, "0.04", false, null, Infinity]) {
      expect(() => read(tissue, bad)).toThrow("foldAsymmetry");
    }
  }
  expect(foldMechanics({ ...custom, foldAsymmetry: NaN }, true)).toEqual({ ...custom, foldAsymmetry: 0 });
});

test("the four-dial fit preserves even a manually adjusted asymmetry on apply and undo", () => {
  expect(Object.keys(custom)).toEqual(FIT_MECHANICS.map(({ key }) => key));
  const start = { ...custom, foldAsymmetry: 0.03 };
  const next = { ...start, upperMass: 1.02, restGap: 0.91 };
  const applied = fittedMechanics({ ...start, foldAsymmetry: 0.06 }, next);
  expect(applied).toEqual({ ...next, foldAsymmetry: 0.06 });
  expect(fittedMechanics(applied, start)).toEqual({ ...custom, foldAsymmetry: 0.06 });
});

test("layout 11 appends fold asymmetry in source slot 29 and keeps zero distinct from absent", () => {
  expect(LAYOUT_VERSION).toBe(11);
  expect(SOURCE_KEYS.indexOf("restGap")).toBe(28);
  expect(SOURCE_KEYS.indexOf("foldAsymmetry")).toBe(29);
  const memory = new WebAssembly.Memory({ initial: 1 });
  const x = { memory, engine_values: () => 0, engine_set_source: () => 0 } as unknown as EngineExports;
  const slots = new Float64Array(memory.buffer, 0, 32);
  setSource(x, 0, { foldAsymmetry: 0.12 });
  expect(slots[29]).toBe(0.12);
  expect(slots[28]).toBeNaN();
  setSource(x, 0, { foldAsymmetry: 0 });
  expect(slots[29]).toBe(0);
  setSource(x, 0, { restGap: 1 });
  expect(slots[29]).toBeNaN();
});
