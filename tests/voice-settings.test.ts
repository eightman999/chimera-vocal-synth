import { expect, test } from "bun:test";
import { initEngine } from "./harness.ts";
import { readVoiceSettings, voiceSettings } from "../src/ui/voiceSettings.ts";
import { TYPE_KEYS } from "../src/ui/body.ts";

await initEngine();
const { DEFAULT_SOURCE, VOICE_TYPES } = await import("../src/wasm/engine.ts");

const voice = () => voiceSettings({
  body: { female: 0.35, child: 0.3, thickness: 1.15, tube: 0.89, take: 41, low: 49, high: 68 },
  source: { ...DEFAULT_SOURCE, pressure: 8.4, breathiness: 0.28 },
  onset: -0.3, chest: 0.75, strain: 0.5, raw: 0.1, inhale: 0.2,
});

test("the CLI's saved person matches the browser file format", async () => {
  const file = Bun.file(new URL("../crates/chimera-cli/tests/voice-settings.json", import.meta.url));
  const data = await file.json();
  const settings = readVoiceSettings(JSON.stringify(data), VOICE_TYPES);
  expect(settings).toEqual(data);
  expect(voiceSettings({ ...settings, ...settings.source, voiceType: settings.voice })).toEqual(data);
});

test("the physical voice travels without pitch, lyrics, audio or style", () => {
  const current = voice();
  expect(Object.keys(current.source).sort()).toEqual([...TYPE_KEYS, "chest", "onset"].sort());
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
    const v = voiceSettings({ ...voice(), voiceType: t.id, body: t.body, source: { ...DEFAULT_SOURCE, ...t.source }, chest: 0, onset: 0 });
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
