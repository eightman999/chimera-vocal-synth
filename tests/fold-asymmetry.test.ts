import { expect, test } from "bun:test";
import { FIT_DIALS, FIT_MECHANICS, foldMechanics, fittedMechanics, readVoiceSettings, voiceSettings } from "../src/ui/voiceSettings.ts";
import { LAYOUT_VERSION, VALUE_SLOTS, SOURCE_KEYS, setSource, type EngineExports } from "../src/wasm/wire.ts";

const custom = { upperMass: 0.97, foldCoupling: 1.04, foldDamping: 1.12, restGap: 0.83 };

test("four-dial files keep their settings with symmetric folds, and a manual offset travels even when off", async () => {
  const data = await Bun.file(new URL("../crates/chimera-cli/tests/voice-settings.json", import.meta.url)).json();
  const read = (tissue: number, foldAsymmetry?: unknown) => readVoiceSettings(JSON.stringify({
    ...data, voice: undefined, source: { ...data.source, ...custom, tissue, foldAsymmetry },
  }));
  for (const tissue of [0, 1]) {
    expect(foldMechanics(read(tissue).source)).toEqual({ ...custom, foldAsymmetry: 0, abdomen: 0.35, larynxHeight: 0, pharynxWidth: 1 });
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
  expect(foldMechanics({ ...custom, foldAsymmetry: NaN }, true)).toEqual({ ...custom, foldAsymmetry: 0, abdomen: 0.35, larynxHeight: 0, pharynxWidth: 1 });
});

test("older voices use a 35% abdominal share and new voices keep it independently of Tissue", async () => {
  const data = await Bun.file(new URL("../crates/chimera-cli/tests/voice-settings.json", import.meta.url)).json();
  for (const tissue of [0, 1]) {
    const source = { ...data.source, ...custom, tissue, foldAsymmetry: 0.04 };
    const read = (abdomen?: unknown) => readVoiceSettings(JSON.stringify({ ...data, voice: undefined, source: { ...source, abdomen } }));
    expect(read().source.abdomen).toBe(0.35);
    for (const abdomen of [0.14, 0.35, 0.47, 0.55]) {
      const input = read(abdomen);
      const saved = voiceSettings({ ...input, ...input.source });
      expect(saved.source).toMatchObject({ ...custom, tissue, foldAsymmetry: 0.04, abdomen });
      expect(readVoiceSettings(JSON.stringify(saved))).toEqual(input);
    }
    for (const bad of [0.139, 0.551, "0.35", false, null, NaN, Infinity]) {
      expect(() => read(bad)).toThrow("abdomen");
      expect(foldMechanics({ ...source, abdomen: bad }, true)).toEqual({ ...custom, foldAsymmetry: 0.04, abdomen: 0.35, larynxHeight: 0, pharynxWidth: 1 });
    }
  }
});

test("the four-dial fit preserves manual asymmetry, breathing and tract shape on apply and undo", () => {
  expect(Object.keys(custom)).toEqual(FIT_MECHANICS.map(({ key }) => key));
  const start = { ...custom, foldAsymmetry: 0.03, abdomen: 0.52, larynxHeight: 0.4, pharynxWidth: 1.06 };
  const next = { ...start, upperMass: 1.02, restGap: 0.91, larynxHeight: -0.8 };
  const applied = fittedMechanics({ ...start, foldAsymmetry: 0.06, abdomen: 0.22 }, next);
  expect(applied).toEqual({ ...next, foldAsymmetry: 0.06, abdomen: 0.22, larynxHeight: 0.4 });
  expect(fittedMechanics({ ...applied, abdomen: 0.41, pharynxWidth: 0.9 }, start)).toEqual({ ...start, foldAsymmetry: 0.06, abdomen: 0.41, pharynxWidth: 0.9 });
});

test("applying or undoing a throat fit touches only the proposed controls, including zero height", () => {
  const start = { ...custom, foldAsymmetry: 0.08, abdomen: 0.45, larynxHeight: 0.2, pharynxWidth: 1.08 };
  const proposal = { ...start, upperMass: 1.2, abdomen: 0.22, foldAsymmetry: 0, larynxHeight: 0, pharynxWidth: 1 };
  const both = FIT_DIALS.filter(({ key }) => key === "larynxHeight" || key === "pharynxWidth");
  const applied = fittedMechanics(start, proposal, both);
  expect(applied).toEqual({ ...start, larynxHeight: 0, pharynxWidth: 1 });
  const manual = { ...applied, restGap: 1.13, pharynxWidth: 1.21 };
  const height = both.filter(({ key }) => key === "larynxHeight");
  expect(fittedMechanics(manual, start, height)).toEqual({ ...manual, larynxHeight: 0.2 });
  expect(fittedMechanics(manual, start, both)).toEqual({ ...start, restGap: 1.13 });
  expect(fittedMechanics(manual, start, [])).toEqual(manual);
});

test("layout 13 appends resonance controls after abdomen and clears exactly 40 slots", () => {
  expect(LAYOUT_VERSION).toBe(13);
  expect(VALUE_SLOTS).toBe(40);
  expect(SOURCE_KEYS.indexOf("larynxHeight")).toBe(31);
  expect(SOURCE_KEYS.indexOf("pharynxWidth")).toBe(32);
  expect(SOURCE_KEYS.indexOf("restGap")).toBe(28);
  expect(SOURCE_KEYS.indexOf("foldAsymmetry")).toBe(29);
  expect(SOURCE_KEYS.indexOf("abdomen")).toBe(30);
  const memory = new WebAssembly.Memory({ initial: 1 });
  const x = { memory, engine_values: () => 0, engine_set_source: () => 0 } as unknown as EngineExports;
  const slots = new Float64Array(memory.buffer, 0, VALUE_SLOTS + 1);
  slots[VALUE_SLOTS] = 123;
  setSource(x, 0, { foldAsymmetry: 0.12, abdomen: 0.47, larynxHeight: -0.4, pharynxWidth: 1.25 });
  expect(slots[29]).toBe(0.12);
  expect(slots[28]).toBeNaN();
  expect(slots[30]).toBe(0.47);
  expect(slots[31]).toBe(-0.4);
  expect(slots[32]).toBe(1.25);
  expect(slots[39]).toBeNaN();
  expect(slots[VALUE_SLOTS]).toBe(123);
  setSource(x, 0, { foldAsymmetry: 0 });
  expect(slots[29]).toBe(0);
  expect(slots[30]).toBeNaN();
  expect(slots[31]).toBeNaN();
  expect(slots[32]).toBeNaN();
  setSource(x, 0, { restGap: 1 });
  expect(slots[29]).toBeNaN();
});
