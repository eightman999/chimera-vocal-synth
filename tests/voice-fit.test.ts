import { expect, test } from "bun:test";
import { initEngine, wasmModule } from "./harness.ts";
import { fitVowels, harmonicLevels, UnclearVowel, voiceDials } from "../src/song/fitVowels.ts";
import { vowelProbe, PROBE_RATE } from "../src/song/vowelProbe.ts";
import type { VoiceBasis, VowelClip } from "../src/song/voiceFit.ts";

await initEngine();
const { DEFAULT_SOURCE, NEUTRAL, restTip, singerPreset } = await import("../src/wasm/engine.ts");
const basis: VoiceBasis = {
  ...singerPreset("solo"), body: { female: 0, child: 0, take: 1 }, source: DEFAULT_SOURCE,
  chest: 0, onset: 0, nasal: 0,
};

test("microphone gain and polarity do not affect relative harmonic levels", () => {
  for (const hz of [83, 220, 587]) {
    const pcm = Float32Array.from({ length: 9600 }, (_, i) => {
      const phase = 2 * Math.PI * i * hz / PROBE_RATE;
      return 0.4 * Math.sin(phase) + 0.2 * Math.cos(2 * phase);
    });
    const levels = harmonicLevels(pcm, PROBE_RATE, hz);
    expect(levels[0] - levels[1]).toBeCloseTo(6.02, 1);
    expect(harmonicLevels(pcm.map((s) => -s / 32), PROBE_RATE, hz)).toEqual(levels);
  }
});

test("a bad clip identifies the vowel, and duplicate labels are not extra evidence", () => {
  const clip: VowelClip = { pcm: new Float32Array(PROBE_RATE), rate: PROBE_RATE, vowel: "e" };
  const run = (clips: VowelClip[]) => fitVowels({ module: wasmModule, basis, clips }, () => {});
  expect(() => run([])).toThrow();
  expect(() => run([clip, clip])).toThrow("one clip per vowel");
  expect(() => run([clip])).toThrow(UnclearVowel);
});

test("kana fits use the five sung Japanese targets, including the compressed う", () => {
  const plain = vowelProbe(wasmModule, basis);
  const japanese = vowelProbe(wasmModule, { ...basis, kana: true });
  const dials = voiceDials(basis);
  for (const vowel of ["u", "a", "i", "e", "o"] as const) {
    const a = plain(dials, vowel, 196);
    const b = japanese(dials, vowel, 196);
    expect(b.every(Number.isFinite) && b.some((x) => Math.abs(x) > 0.01)).toBe(true);
    expect(b.some((x, i) => Math.abs(x - a[i]) > 0.001)).toBe(true);
  }
}, 15000);

test("Fry must not shift a trial off the pitch used to measure its harmonics", () => {
  const creaky = { ...basis, source: { ...basis.source, fry: 0.5 } };
  const dials = voiceDials(basis);
  const comparison = vowelProbe(wasmModule, creaky)(dials, "a", 220);
  const reference = vowelProbe(wasmModule, basis)(dials, "a", 220);
  expect(comparison.every((x, i) => x === reference[i])).toBe(true);
  expect(creaky.source.fry).toBe(0.5);
});

test("offline trials carry Sing's ring, palate and initial tongue position", () => {
  const tip = restTip(NEUTRAL.jaw, NEUTRAL.tbX, NEUTRAL.tbY);
  const pose = { ...NEUTRAL, ttX: tip.x, ttY: tip.y };
  const tone = (settings: VoiceBasis) => vowelProbe(wasmModule, settings)(voiceDials(settings), "a", 196);
  const reference = tone(basis);
  expect(tone({ ...basis, artic: pose, tipFree: true })).toEqual(reference);
  for (const change of [{ epilarynx: 1 }, { velum: 0.8 }]) {
    const other = tone({ ...basis, artic: { ...pose, ...change }, tipFree: true });
    expect(other.some((x, i) => Math.abs(x - reference[i]) > 0.001)).toBe(true);
  }
});

test("a held vowel yields dial suggestions without changing the instrument or carrying over recorded audio", () => {
  const original = structuredClone(basis);
  const probe = vowelProbe(wasmModule, basis);
  const target = voiceDials(basis);
  target.body.size = 1.06;
  target.body.thickness = 1.18;
  target.body.tube = 0.91;
  target.source.tension = 0.74;
  target.source.brightness = 0.09;
  const pcm = new Float32Array(PROBE_RATE / 2);
  pcm.set(probe(target, "a", 196), 7200);
  const copy = pcm.slice();
  const progress: number[] = [];
  const result = fitVowels({ module: wasmModule, basis, clips: [{ pcm, rate: PROBE_RATE, vowel: "a" }] }, (p) => progress.push(p));
  expect(progress.at(-1)).toBe(1);
  expect(progress.every((p, i) => p > (progress[i - 1] ?? 0))).toBe(true);
  expect(result.pitches[0].hz).toBeCloseTo(196, -1);
  expect(result.after).toBeLessThan(result.before - 0.5);
  expect(Object.keys(result.dials.body).sort()).toEqual(["fossa", "size", "thickness", "throat", "tube"]);
  expect(Object.keys(result.dials.source).sort()).toEqual(["breathiness", "brightness", "tension"]);
  expect(JSON.stringify(result).length).toBeLessThan(500);
  expect(basis).toEqual(original);
  expect(pcm).toEqual(copy);
  // A different vowel at a different pitch comes solely from a fresh engine.
  const recreated = vowelProbe(wasmModule, original);
  const voice = recreated(JSON.parse(JSON.stringify(result.dials)), "o", 247);
  expect(voice).toEqual(probe(result.dials, "o", 247));
  expect(voice).not.toEqual(probe(voiceDials(basis), "o", 247));
}, 30000);
