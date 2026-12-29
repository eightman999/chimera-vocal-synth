import { expect, test } from "bun:test";
import { measureVowel } from "../src/song/vowelMeasure.ts";
import { initEngine, wasmModule } from "./harness.ts";
import { fitVowels, harmonicLevels, placementSteps, UnclearVowel, voiceDials } from "../src/song/fitVowels.ts";
import { fitProbe, vowelProbe, PROBE_RATE } from "../src/song/vowelProbe.ts";
import { checkFitClips, fitFiles, type FitRetry, type VoiceBasis, type VowelClip } from "../src/song/voiceFit.ts";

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

test("only the same decoded recording at the same rate conflicts across vowel labels", () => {
  const a: VowelClip = { vowel: "a", pcm: new Float32Array([0.1, 0.2, 0.3]), rate: 48000 };
  const i: VowelClip = { vowel: "i", pcm: a.pcm.slice(), rate: a.rate };
  const u: VowelClip = { vowel: "u", pcm: i.pcm.slice(1), rate: i.rate };
  expect(() => checkFitClips([a, u, i])).toThrow("I: same recording as A");
  expect(() => fitVowels({ module: wasmModule, basis: { ...basis, kana: true }, clips: [a, i] }, () => {}))
    .toThrow("い: same recording as あ");
  checkFitClips([a, u, { ...i, rate: 44100 }]);
  i.pcm[2] += 0.00001;
  checkFitClips([a, u, i]);
});

test("placement and tissue refinements are exclusive before decoding or starting a worker", async () => {
  expect(() => fitVowels({ module: wasmModule, basis, clips: [], fitTissue: true, fitPlacement: true },
    () => {})).toThrow("either tissue or placement");
  await expect(fitFiles(wasmModule, () => { throw new Error("unexpected worker"); }, basis, {},
    new AbortController().signal, () => {}, true, {}, true)).rejects.toThrow("either tissue or placement");
});

test("placement searches axes then corners relative to the manual settings, without duplicate limits", () => {
  expect(placementSteps({})).toEqual([
    { larynxHeight: -0.2 }, { larynxHeight: 0.2 }, { pharynxWidth: 0.92 }, { pharynxWidth: 1.08 },
    { larynxHeight: -0.2, pharynxWidth: 0.92 }, { larynxHeight: -0.2, pharynxWidth: 1.08 },
    { larynxHeight: 0.2, pharynxWidth: 0.92 }, { larynxHeight: 0.2, pharynxWidth: 1.08 },
  ]);
  for (const larynxHeight of [-0.8, -0.73, 0.71, 0.8]) {
    for (const pharynxWidth of [0.75, 0.77, 1.27, 1.3]) {
      const centre = { larynxHeight, pharynxWidth };
      const grid = placementSteps(centre).map((patch) => ({ ...centre, ...patch }));
      const n = (Math.abs(larynxHeight) === 0.8 ? 2 : 3) * ([0.75, 1.3].includes(pharynxWidth) ? 2 : 3);
      expect(new Set([centre, ...grid].map((p) => JSON.stringify(p))).size).toBe(n);
      expect(grid).toHaveLength(n - 1);
      for (const p of grid) {
        expect(p.larynxHeight >= -0.8 && p.larynxHeight <= 0.8).toBe(true);
        expect(p.pharynxWidth >= 0.75 && p.pharynxWidth <= 1.3).toBe(true);
        expect(Math.abs(p.larynxHeight - larynxHeight)).toBeLessThanOrEqual(0.2 + 1e-10);
        expect(Math.abs(p.pharynxWidth - pharynxWidth)).toBeLessThanOrEqual(0.08 + 1e-10);
      }
    }
  }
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
  const retry: FitRetry = {};
  const request = { module: wasmModule, basis, fitTissue: true, clips: [{ pcm, rate: PROBE_RATE, vowel: "a" as const }] };
  const result = fitVowels(request, (p) => progress.push(p), retry);
  expect(progress.length).toBe(33);
  expect(progress.at(-1)).toBe(1);
  expect(progress.every((p, i) => p > (progress[i - 1] ?? 0))).toBe(true);
  expect(result.pitches[0].hz).toBeCloseTo(196, -1);
  expect(result.after).toBeLessThan(result.before - 0.5);
  expect(Object.keys(result.dials.body).sort()).toEqual(["fossa", "size", "thickness", "throat", "tube"]);
  expect(Object.keys(result.dials.source).sort()).toEqual(["breathiness", "brightness", "tension"]);
  const steps: number[] = [];
  expect(fitVowels({ module: wasmModule, basis, fitPlacement: true, clips: [{ pcm, rate: PROBE_RATE, vowel: "a" }] },
    (p) => steps.push(p))).toEqual(result);
  expect(steps).toHaveLength(33);
  expect(JSON.stringify(result).length).toBeLessThan(500);
  const trials = Object.values(retry.plain!.trials!);
  expect(trials.length).toBeGreaterThan(1);
  expect(trials.length).toBeLessThanOrEqual(33);
  expect(trials.every((e) => typeof e === "number" && e >= 0)).toBe(true);
  const repeated: number[] = [];
  expect(fitVowels(request, (p) => repeated.push(p), retry)).toEqual(result);
  expect(repeated).toEqual(progress);
  expect(result).not.toHaveProperty("trials");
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
  const run = (fitTissue: boolean, retry: FitRetry, steps: number) => {
    const progress: number[] = [];
    const result = fitVowels({ module: wasmModule, basis: singer, clips: [{ pcm, rate: PROBE_RATE, vowel: "a" }], fitTissue },
      (fraction) => progress.push(fraction), retry);
    expect(progress.length).toBe(steps);
    expect(progress.at(-1)).toBe(1);
    expect(progress.every((p, i) => p > (progress[i - 1] ?? 0))).toBe(true);
    return result;
  };
  const fromNormal: FitRetry = {}, fromExtra: FitRetry = {};
  const normal = run(false, fromNormal, 33), extra = run(true, fromExtra, 41);
  expect(run(true, fromNormal, 8)).toEqual(extra);
  expect(run(false, fromExtra, 1)).toEqual(normal);
  expect(run(false, fromNormal, 1)).toEqual(normal);
  expect(extra.before).toBe(normal.before);
  expect(extra.pitches).toEqual(normal.pitches);
  expect(extra.dials.body).toEqual(normal.dials.body);
  expect(extra.dials.source).toMatchObject(normal.dials.source);
  expect(extra.dials.source).not.toHaveProperty("foldAsymmetry");
  expect(extra.dials.source).not.toHaveProperty("abdomen");
  expect(extra.dials.source).not.toHaveProperty("larynxHeight");
  expect(extra.dials.source).not.toHaveProperty("pharynxWidth");
  expect(Object.keys(normal.dials.source)).toHaveLength(3);
  expect(extra.after).toBeLessThan(normal.after);
  expect(Object.keys(extra.dials.source).length).toBeGreaterThan(3);
  for (const k of ["upperMass", "foldCoupling", "foldDamping", "restGap"] as const) {
    expect(Math.abs((extra.dials.source[k] ?? 1) - 1)).toBeLessThanOrEqual((k === "restGap" ? 0.08 : 0.05) + 1e-8);
  }
  expect(singer).toEqual(original);
}, 45000);

test("each refinement starts from the plain fit and reuses only matching trials", () => {
  const singer = { ...basis, tissue: 1, source: { ...basis.source, larynxHeight: -0.23, pharynxWidth: 1.06, restGap: 0.96 } };
  const original = structuredClone(singer);
  const probe = vowelProbe(wasmModule, singer);
  const target = voiceDials(singer);
  Object.assign(target.source, { larynxHeight: 0.38, pharynxWidth: 0.8 });
  const pcm = new Float32Array(PROBE_RATE / 2);
  pcm.set(probe(target, "a", 196), 7200);
  const clips: VowelClip[] = [{ vowel: "a", pcm, rate: PROBE_RATE }];
  const run = (retry: FitRetry, kind: "plain" | "placement" | "tissue", count: number) => {
    const steps: number[] = [];
    const result = fitVowels({ module: wasmModule, basis: singer, clips,
      fitPlacement: kind === "placement", fitTissue: kind === "tissue" }, (f) => steps.push(f), retry);
    expect(steps).toEqual(Array.from({ length: count }, (_, i) => (i + 1) / count));
    return result;
  };
  const retry: FitRetry = {};
  const fresh = run(retry, "placement", 41);
  const plain = run(retry, "plain", 1);
  expect(plain.dials.source).not.toHaveProperty("larynxHeight");
  expect(plain.dials.source).not.toHaveProperty("pharynxWidth");
  const { hz, start, end } = measureVowel(pcm, PROBE_RATE);
  const ref = harmonicLevels(pcm.subarray(start, end), PROBE_RATE, hz);
  let best = plain;
  for (const patch of placementSteps(singer.source)) {
    const dials = { body: plain.dials.body, source: { ...plain.dials.source, ...patch } };
    const trial = probe(dials, "a", hz, "fit");
    if (!trial) continue;
    const levels = harmonicLevels(trial, PROBE_RATE, hz);
    const after = Math.sqrt(ref.reduce((sum, x, i) => sum + (levels[i] - x) ** 2, 0) / ref.length);
    if (after < best.after && plain.after - after >= 0.001) best = { ...plain, dials, after };
  }
  expect(fresh).toEqual(best);
  expect(fresh.after).toBeLessThan(plain.after);
  expect(fresh.dials.source).not.toHaveProperty("restGap");
  const shapeErrors = structuredClone(retry.plain!.trials!);
  expect(Object.keys(shapeErrors)).toHaveLength(8);
  const tissue = run(retry, "tissue", 8);
  expect(tissue.dials.source).not.toHaveProperty("larynxHeight");
  expect(tissue.dials.source).not.toHaveProperty("pharynxWidth");
  const both = structuredClone(retry.plain!.trials!);
  expect(Object.keys(both)).toHaveLength(16);
  expect(both).toMatchObject(shapeErrors);
  expect(run(retry, "placement", 8)).toEqual(fresh);
  expect(run(retry, "tissue", 8)).toEqual(tissue);
  expect(retry.plain!.trials).toEqual(both);
  expect(run(retry, "plain", 1)).toEqual(plain);
  // Even a perfect trial cannot beat this checkpoint by the displayed 0.001 dB.
  const nearExact = { ...retry, plain: { ...retry.plain!, error: 0.0005 ** 2 } };
  expect(run(nearExact, "placement", 8)).toEqual({ ...plain, after: 0.0005 });
  expect(singer).toEqual(original);
}, 90000);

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

test("pulse Fit reuses only its own trial buffer", () => {
  const own = vowelProbe(wasmModule, basis);
  const score = fitProbe(wasmModule, basis);
  const dials = voiceDials(basis);
  const first = own(dials, "a", 196);
  const saved = first.slice();
  const trial = score(dials, "a", 196)!;
  expect(trial).toEqual(first);
  const next = score(dials, "e", 247)!;
  expect(next.buffer).toBe(trial.buffer);
  expect(next).toEqual(own(dials, "e", 247));
  expect(first).toEqual(saved);
});

test("Fit does not hear the tail of a slow trial in the next vowel", () => {
  const type = VOICE_TYPES.find((v) => v.id === "intimate")!;
  const s = { ...basis, ...singerPreset(type.style), body: { ...type.body, take: 1 },
    source: { ...DEFAULT_SOURCE, ...type.source }, kana: true, tissue: 1 };
  const dials = voiceDials(s);
  const own = vowelProbe(wasmModule, s);
  const score = fitProbe(wasmModule, s);
  const u = own(dials, "u", 196, "fit")!;
  const saved = u.slice();
  expect(u).not.toEqual(own(dials, "u", 196)); // Requires the extended half second.
  const previous = score(dials, "u", 196)!;
  expect(previous).toEqual(saved);
  const a = own(dials, "a", 220);
  const current = score(dials, "a", 220)!;
  expect(current.buffer).toBe(previous.buffer);
  expect(current).toEqual(a); // The first 200 ms are already stable.
  expect(new Float32Array(current.buffer).subarray(9600).every((v) => v === 0)).toBe(true);
  expect(own(dials, "a", 220, "fit")).toEqual(a);
  expect(u).toEqual(saved); // Public probe results remain independent.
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
  const retry: FitRetry = {};
  const fit = fitVowels({ module: wasmModule, basis: singer, clips: [{ vowel: "a", pcm, rate: PROBE_RATE }] }, () => {}, retry);
  expect(fit.pitches).toEqual([{ vowel: "a", hz: chosen.hz }]);
  expect(fit.before).toBeCloseTo(expected, 9);
  // The penultimate sample of the window affects the spectrum but falls
  // after the last decimated pitch sample. Equal Hz alone must not hit.
  const changed = pcm.slice(0, chosen.end);
  changed[changed.length - 2] += 0.5;
  expect(measureVowel(changed, PROBE_RATE).hz).toBe(chosen.hz);
  const clip: VowelClip = { vowel: "a", pcm, rate: PROBE_RATE };
  const checkpoint = retry.plain;
  const miss = (voice: VoiceBasis, c: VowelClip, cache = retry) => {
    const progress: number[] = [];
    expect(() => fitVowels({ module: wasmModule, basis: voice, clips: [c], fitTissue: true }, (p) => {
      progress.push(p);
      throw new Error("cancel");
    }, cache)).toThrow("cancel");
    expect(progress).toEqual([1 / 41]);
    expect(cache.plain).toBe(checkpoint);
  };
  miss(singer, { ...clip, pcm: changed });
  miss(singer, { ...clip, vowel: "i" });
  miss({ ...singer, kana: false }, clip);
  miss({ ...singer, source: { ...singer.source, foldAsymmetry: 0.03 } }, clip);
  miss({ ...singer, source: { ...singer.source, abdomen: 0.52 } }, clip);
  miss({ ...singer, source: { ...singer.source, larynxHeight: -0.25 } }, clip);
  miss({ ...singer, source: { ...singer.source, pharynxWidth: 1.22 } }, clip);
  miss(singer, clip, { module: structuredClone(wasmModule), plain: checkpoint });
  expect(() => fitVowels({ module: wasmModule, basis: singer, clips: [{ ...clip, pcm: new Float32Array(pcm.length) }] },
    () => {}, retry)).toThrow(UnclearVowel);
  const progress: number[] = [];
  const repeat = fitVowels({ module: wasmModule, basis: structuredClone(singer), clips: [structuredClone(clip)] },
    (p) => progress.push(p), retry);
  expect(progress).toEqual([1]);
  expect(repeat).toEqual(fit);
}, 30000);
