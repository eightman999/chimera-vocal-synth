import { expect, test } from "bun:test";
import { initEngine } from "./harness.ts";
import { DEFAULT_MECHANICS, MECHANICS, foldMechanics, readVoiceSettings, voiceSettings } from "../src/ui/voiceSettings.ts";
import { TYPE_KEYS } from "../src/ui/body.ts";

await initEngine();
const { DEFAULT_SOURCE, VOICE_TYPES } = await import("../src/wasm/engine.ts");

const voice = () => voiceSettings({
  body: { female: 0.35, child: 0.3, thickness: 1.15, tube: 0.89, take: 41, low: 49, high: 68 },
  source: { ...DEFAULT_SOURCE, pressure: 8.4, breathiness: 0.28 },
  onset: -0.3, chest: 0.75, tissue: 1, strain: 0.5, raw: 0.1, inhale: 0.2,
});

test("the CLI's saved person matches the browser file format", async () => {
  const file = Bun.file(new URL("../crates/chimera-cli/tests/voice-settings.json", import.meta.url));
  const data = await file.json();
  const settings = readVoiceSettings(JSON.stringify(data), VOICE_TYPES);
  expect(settings).toEqual({ ...data, source: { tissue: 0, ...DEFAULT_MECHANICS, ...data.source } });
  expect(voiceSettings({ ...settings, ...settings.source, voiceType: settings.voice })).toEqual(settings);
});

test("a legacy voice restores the pulse source and a new voice remembers its fold model", () => {
  const v = voice();
  expect(v.source.tissue).toBe(1);
  const read = (tissue?: unknown) => readVoiceSettings(JSON.stringify({ ...v, source: { ...v.source, tissue } }));
  expect(read(1)).toEqual(v);
  expect(read().source.tissue).toBe(0);
  expect(read(0)).toEqual(read());
  for (const invalid of [-1, 0.25, 2, "1", true, null]) expect(() => read(invalid)).toThrow("tissue");
});

test("fold mechanics survive a disabled model, and each missing dial alone returns to neutral", () => {
  const base = voice();
  const scale = { upperMass: 0.8, foldCoupling: 1.2, foldDamping: 0.91, restGap: 1.3, foldAsymmetry: 0.08, abdomen: 0.47, larynxHeight: -0.75, pharynxWidth: 1.26 };
  for (const tissue of [0, 1]) {
    const v = voiceSettings({ ...base, ...base.source, tissue, source: { ...base.source, ...scale } });
    expect(v.source).toEqual({ ...base.source, ...scale, tissue });
    const read = (patch: Record<string, unknown>) => readVoiceSettings(JSON.stringify({ ...v, source: { ...v.source, ...patch } }));
    expect(read({})).toEqual(v);
    for (const { key, min, max } of MECHANICS) {
      expect(read({ [key]: undefined }).source).toEqual({ ...v.source, [key]: DEFAULT_MECHANICS[key] });
      for (const boundary of [min, max]) expect(read({ [key]: boundary }).source[key]).toBe(boundary);
      for (const bad of [min - 0.001, max + 0.001, null, false, "1", [1], NaN, Infinity]) {
        expect(() => read({ [key]: bad })).toThrow(key);
      }
    }
  }
  expect(foldMechanics({ ...scale, restGap: "1" }, true)).toEqual({ ...scale, restGap: 1 });
});

test("the physical voice travels without pitch, lyrics, audio or style", () => {
  const current = voice();
  expect(Object.keys(current.source).sort()).toEqual([...TYPE_KEYS, "chest", "onset", "tissue", ...Object.keys(DEFAULT_MECHANICS)].sort());
  const score = {
    ...current, preset: "solo", lyrics: "あ", notes: [[65, 1]], files: ["secret.wav"], pitches: [{ hz: 192 }],
    body: { ...current.body, other: 17 }, source: { ...current.source, f0: 184, vibratoDepth: 56, other: null },
  };
  expect(readVoiceSettings(JSON.stringify(score))).toEqual(current);
  expect(JSON.stringify(current).length).toBeLessThan(900);
  // Some CLI scores leave both notes of the comfortable range to the build.
  const automatic = { ...score, body: { ...score.body, low: undefined, high: undefined } };
  expect(readVoiceSettings(JSON.stringify(automatic)).body).toEqual({ ...current.body, low: 0, high: 0 });
});

test("every built-in voice has a valid round trip", () => {
  for (const t of VOICE_TYPES) {
    const v = voiceSettings({ ...voice(), voiceType: t.id, body: t.body, source: { ...DEFAULT_SOURCE, ...t.source }, chest: 0, onset: 0, tissue: 0 });
    expect(v.voice).toBe(t.id);
    expect(readVoiceSettings(JSON.stringify(v), VOICE_TYPES)).toEqual(v);
  }
  expect(() => readVoiceSettings(JSON.stringify({ ...voice(), voice: "unknown" }), VOICE_TYPES)).toThrow();
});

test("reject incomplete or out-of-range voice files before assigning any dial", () => {
  const v = voice();
  for (const patch of [{ low: 22 }, { high: 51 }, { high: null }, { low: 40.1 }, { thickness: 1.31 },
    { fossa: 0.79 }, { take: 0.1 }, { take: 101 }, { tube: "1" }, { sinuses: false }, { female: -1e-6 }]) {
    expect(() => readVoiceSettings(JSON.stringify({ ...v, body: { ...v.body, ...patch } }))).toThrow();
  }
  for (const patch of [{ pressure: 23 }, { onset: -1.1 }, { chest: null }, { falsetto: "0" }, { growl: undefined }]) {
    expect(() => readVoiceSettings(JSON.stringify({ ...v, source: { ...v.source, ...patch } }))).toThrow();
  }
  for (const bad of ["null", "[]", "garbage", "{}", JSON.stringify(v).replace('"raw":0.1', '"raw":1e999')]) {
    expect(() => readVoiceSettings(bad)).toThrow();
  }
});
