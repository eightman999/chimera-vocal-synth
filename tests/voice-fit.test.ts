import { expect, test } from "bun:test";
import { measureVowel } from "../src/song/vowelMeasure.ts";
import { initEngine, wasmModule } from "./harness.ts";
import { fitVowels, harmonicLevels, UnclearVowel, voiceDials } from "../src/song/fitVowels.ts";
import { vowelProbe, PROBE_RATE } from "../src/song/vowelProbe.ts";
import type { VoiceBasis, VowelClip } from "../src/song/voiceFit.ts";

await initEngine();
const { DEFAULT_SOURCE, NEUTRAL, restTip, singerPreset, VOICE_TYPES } = await import("../src/wasm/engine.ts");
const basis: VoiceBasis = {
  ...singerPreset("solo"), body: { female: 0, child: 0, take: 1 }, source: DEFAULT_SOURCE,
  chest: 0, onset: 0, tissue: 0, nasal: 0,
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

test("offline vowel trials follow the singing tissue switch, independent of the source used by Play", () => {
  const probe = (tissue: number, shared: number) => vowelProbe(wasmModule, {
    ...basis, kana: true, tissue, source: { ...basis.source, tissue: shared },
  })(voiceDials(basis), "a", 196);
  const original = probe(0, 0);
  const physical = probe(1, 0);
  expect(physical.every(Number.isFinite) && physical.some((x) => Math.abs(x) > 0.001)).toBe(true);
  expect(physical.some((x, i) => Math.abs(x - original[i]) > 0.001)).toBe(true);
  expect(probe(0, 1)).toEqual(original);
  expect(probe(1, 1)).toEqual(physical);
});

test("Fit keeps each mechanical multiplier fixed, and only the physical source uses it", () => {
  const probe = (tissue: number, patch: VoiceBasis["source"]) => {
    const singer = { ...basis, kana: true, tissue, source: { ...basis.source, ...patch } };
    return vowelProbe(wasmModule, singer)(voiceDials(singer), "a", 196);
  };
  const pulse = probe(0, {}), physical = probe(1, {});
  for (const key of ["upperMass", "foldCoupling", "foldDamping", "restGap"] as const) {
    expect(DEFAULT_SOURCE[key]).toBe(1);
    expect(probe(0, { [key]: 1.18 })).toEqual(pulse);
    const changed = probe(1, { [key]: 1.18 });
    expect(changed.every(Number.isFinite) && changed.some((x) => Math.abs(x) > 0.001)).toBe(true);
    expect(changed.some((x, i) => Math.abs(x - physical[i]) > 0.001)).toBe(true);
  }
});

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
  // A stale opt-in cannot enable the extended search on the pulse source.
  const result = fitVowels({ module: wasmModule, basis, fitTissue: true, clips: [{ pcm, rate: PROBE_RATE, vowel: "a" }] }, (p) => progress.push(p));
  expect(progress.length).toBe(33);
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

test("mechanical trials require actual fold cycles throughout the probe and keep block-independent audio", () => {
  const dials = voiceDials(basis);
  const checked = (tissue: number, pressure: number) => vowelProbe(wasmModule, {
    ...basis, tissue, source: { ...basis.source, pressure },
  });
  const physical = checked(1, 8);
  expect(physical(dials, "a", 196, true)).toEqual(physical(dials, "a", 196));
  expect(checked(1, 0)(dials, "a", 196, true)).toBeNull();
  // A periodic sound alone must not qualify as observed tissue motion.
  const pulse = checked(0, 8);
  expect(pulse(dials, "a", 196).some((x) => Math.abs(x) > 0.01)).toBe(true);
  expect(pulse(dials, "a", 196, true)).toBeNull();
}, 10000);

test("opt-in tissue refinement adds at most eight trials, keeps the normal fit and only improves its RMS", () => {
  const singer = { ...basis, kana: true, tissue: 1 };
  const original = structuredClone(singer);
  const target = voiceDials(singer);
  Object.assign(target.source, { restGap: 1.28, foldDamping: 1.15 });
  const pcm = new Float32Array(PROBE_RATE / 2);
  pcm.set(vowelProbe(wasmModule, singer)(target, "a", 196), 7200);
  const run = (fitTissue?: boolean) => {
    const progress: number[] = [];
    const result = fitVowels({ module: wasmModule, basis: singer, clips: [{ pcm, rate: PROBE_RATE, vowel: "a" }], fitTissue },
      (fraction) => progress.push(fraction));
    expect(progress.length).toBe(fitTissue ? 41 : 33);
    expect(progress.at(-1)).toBe(1);
    expect(progress.every((p, i) => p > (progress[i - 1] ?? 0))).toBe(true);
    return result;
  };
  const normal = run(), extra = run(true);
  expect(extra.before).toBe(normal.before);
  expect(extra.pitches).toEqual(normal.pitches);
  expect(extra.dials.body).toEqual(normal.dials.body);
  expect(extra.dials.source).toMatchObject(normal.dials.source);
  expect(extra.dials.source).not.toHaveProperty("foldAsymmetry");
  expect(Object.keys(normal.dials.source)).toHaveLength(3);
  expect(extra.after).toBeLessThan(normal.after);
  expect(Object.keys(extra.dials.source).length).toBeGreaterThan(3);
  for (const k of ["upperMass", "foldCoupling", "foldDamping", "restGap"] as const) {
    expect(Math.abs((extra.dials.source[k] ?? 1) - 1)).toBeLessThanOrEqual((k === "restGap" ? 0.08 : 0.05) + 1e-8);
  }
  expect(singer).toEqual(original);
}, 45000);

test("tissue Fit keeps a stable onset and can recover a slow or irregular vowel without changing the pitch", () => {
  for (const [id, vowel, hz] of [["baritone", "a", 196], ["intimate", "u", 220], ["rasp", "a", 196]] as const) {
    const type = VOICE_TYPES.find((v) => v.id === id)!;
    const s = { ...basis, ...singerPreset(type.style), body: { ...type.body, take: 1 },
      source: { ...DEFAULT_SOURCE, ...type.source }, kana: true, tissue: 1 };
    const probe = vowelProbe(wasmModule, s);
    const dials = voiceDials(s);
    const raw = probe(dials, vowel, hz);
    const steady = probe(dials, vowel, hz, "fit");
    expect(steady?.length).toBe(9600);
    if (id === "baritone") expect(steady).toEqual(raw);
    // A fresh render of the same trial is deterministic whichever window wins.
    expect(probe(dials, vowel, hz, "fit")).toEqual(steady);
    const padded = new Float32Array(PROBE_RATE / 2);
    padded.set(steady!, 7680);
    expect(Math.abs(measureVowel(padded, PROBE_RATE).hz / hz - 1)).toBeLessThanOrEqual(0.06);
  }
}, 15000);

test("both fits stop before scoring candidates when the current tissue voice cannot sustain the vowel", () => {
  const pcm = new Float32Array(PROBE_RATE / 2);
  pcm.set(vowelProbe(wasmModule, basis)(voiceDials(basis), "a", 196), 7680);
  const silent = { ...basis, tissue: 1, source: { ...basis.source, pressure: 0 } };
  for (const fitTissue of [false, true]) {
    const progress: number[] = [];
    expect(() => fitVowels({ basis: silent, module: wasmModule, clips: [{ vowel: "a", pcm, rate: PROBE_RATE }], fitTissue },
      (f) => progress.push(f))).toThrow("No steady simulated vowel");
    expect(progress).toHaveLength(0);
  }
}, 15000);

test("a recording that changes pitch and colour contributes just one matched 200 ms window", () => {
  const singer = { ...basis, kana: true, tissue: 1 };
  const probe = vowelProbe(wasmModule, singer);
  const start = voiceDials(singer);
  const other = voiceDials(singer);
  other.body.size = 1.15;
  other.source.breathiness = 0.35;
  const pcm = new Float32Array(PROBE_RATE);
  pcm.set(probe(start, "a", 196), 4800);
  pcm.set(probe(other, "a", 294), 28800);
  const chosen = measureVowel(pcm, PROBE_RATE);
  expect([4800, 28800]).toContain(chosen.start);
  const measured = harmonicLevels(pcm.subarray(chosen.start, chosen.end), PROBE_RATE, chosen.hz);
  const trial = harmonicLevels(probe(start, "a", chosen.hz, "fit")!, PROBE_RATE, chosen.hz);
  const expected = Math.sqrt(measured.reduce((sum, value, i) => sum + (trial[i] - value) ** 2, 0) / measured.length);
  const fit = fitVowels({ module: wasmModule, basis: singer, clips: [{ vowel: "a", pcm, rate: PROBE_RATE }] }, () => {});
  expect(fit.pitches).toEqual([{ vowel: "a", hz: chosen.hz }]);
  expect(fit.before).toBeCloseTo(expected, 9);
}, 30000);
