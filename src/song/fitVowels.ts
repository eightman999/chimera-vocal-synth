/** Analysis by synthesis. A few vowels cannot determine someone's anatomy.
 * Prefer small edits to the chosen voice and never infer identity or range. */
import { FFT, hann } from "../../tools/lib/fft.ts";
import { measureVowel } from "./vowelMeasure.ts";
import { PROBE_RATE, vowelProbe } from "./vowelProbe.ts";
import { checkFitClips, checkFitOptions } from "./voiceFit.ts";
import type { FitRequest, FitRetry, VoiceBasis, VoiceDials, VoiceFit, Vowel, VowelClip } from "./voiceFit.ts";

function spectrumBuffers(rate: number) {
  const length = Math.round(rate * 0.08);
  const n = 2 ** Math.ceil(Math.log2(length * 2));
  return { rate, fft: new FFT(n), w: hann(length), re: new Float64Array(n), im: new Float64Array(n) };
}

/** Energy in each harmonic's neighbourhood, averaged over four windows.
 * Use a common pitch grid for the recording and the sung trial. Keep the
 * harmonics through 6 kHz. A higher note has fewer observations. */
export function harmonicLevels(pcm: Float32Array, rate: number, hz: number): Float64Array {
  return harmonics(pcm, hz, spectrumBuffers(rate));
}

function harmonics(pcm: Float32Array, hz: number, buffers: ReturnType<typeof spectrumBuffers>) {
  const { rate, fft, w, re, im } = buffers;
  const n = fft.n, length = w.length;
  const count = Math.floor(6000 / hz);
  const levels = new Float64Array(count);
  const bins = hz * n / rate;
  for (let j = 0; j < 4; j++) {
    const p = Math.round(j * (pcm.length - length) / 3);
    re.fill(0);
    im.fill(0);
    for (let i = 0; i < length; i++) re[i] = pcm[p + i] * w[i];
    fft.transform(re, im);
    for (let k = Math.ceil(0.5 * bins); k < (count + 0.5) * bins; k++) {
      const h = Math.round(k / bins) - 1;
      levels[h] += re[k] * re[k] + im[k] * im[k];
    }
  }
  const peak = Math.max(...levels);
  if (!Number.isFinite(peak) || !(peak > 0)) throw new Error("No vowel energy");
  // Floor relative to the strongest harmonic, then remove the mean. A
  // louder recording must not bias the body selection or microphone gain.
  let mean = 0;
  for (let i = 0; i < count; i++) {
    levels[i] = Math.max(-48, 10 * Math.log10(levels[i] / peak));
    mean += levels[i] / count;
  }
  for (let i = 0; i < count; i++) levels[i] -= mean;
  // The upper harmonics sparsely sample the resonances. Average nearby
  // log levels so a single trough at this pitch needn't move the whole voice.
  return levels.map((level, i) => {
    const radius = (i + 1) * 0.15;
    let sum = level, weight = 1;
    for (let k = 1; k < radius; k++) {
      const w = 1 - k / radius;
      if (i >= k) { sum += w * levels[i - k]; weight += w; }
      if (i + k < count) { sum += w * levels[i + k]; weight += w; }
    }
    return sum / weight;
  });
}

export function voiceDials({ body, source }: VoiceBasis): VoiceDials {
  const { size = 1, throat = 1, thickness = 1, tube = 1, fossa = 1 } = body;
  const { tension = 0.5, brightness = 0.25, breathiness = 0.15 } = source;
  return { body: { size, throat, thickness, tube, fossa }, source: { tension, brightness, breathiness } };
}

export class UnclearVowel extends Error {
  constructor(readonly vowel: Vowel) {
    super("No steady vowel");
  }
}

function reference({ vowel, pcm, rate }: VowelClip) {
  try {
    const { hz, start, end } = measureVowel(pcm, rate);
    if (hz < 79.5 || hz > 600.5) throw new UnclearVowel(vowel);
    return { vowel, hz, levels: harmonicLevels(pcm.subarray(start, end), rate, hz) };
  } catch {
    throw new UnclearVowel(vowel);
  }
}

// A local neighbourhood of the current voice. Units are the dials'
// fractions. Two passes, coarse then fine, cost at most 33 trials per vowel.
const axes = [
  ["size", 0.04, 0.8, 1.2],
  ["throat", 0.06, 0.8, 1.25],
  ["thickness", 0.12, 0.7, 1.3],
  ["tension", 0.16, 0, 1],
  ["tube", 0.06, 0.85, 1.15],
  ["fossa", 0.08, 0.8, 1.2],
  ["brightness", 0.16, 0, 1],
  ["breathiness", 0.12, 0, 1],
] as const;

// One small step in each direction. Keep the existing fit fixed, including
// the tract, and return only the mechanical multipliers that actually change.
const tissueAxes = [
  ["upperMass", 0.05, 0.8, 1.2],
  ["foldCoupling", 0.05, 0.8, 1.2],
  ["foldDamping", 0.05, 0.8, 1.2],
  ["restGap", 0.08, 0.7, 1.3],
] as const;

// Keep the centre at the user's settings. At a limit omit the blocked
// direction, including corners that would duplicate an axial trial.
export function placementSteps({ larynxHeight = 0, pharynxWidth = 1 }: VoiceBasis["source"]) {
  const heights = [Math.max(-0.8, larynxHeight - 0.2), Math.min(0.8, larynxHeight + 0.2)].filter((h) => h !== larynxHeight);
  const widths = [Math.max(0.75, pharynxWidth - 0.08), Math.min(1.3, pharynxWidth + 0.08)].filter((w) => w !== pharynxWidth);
  return [
    ...heights.map((h) => ({ larynxHeight: h })),
    ...widths.map((w) => ({ pharynxWidth: w })),
    ...heights.flatMap((h) => widths.map((w) => ({ larynxHeight: h, pharynxWidth: w }))),
  ];
}

export function fitVowels({ module, clips, basis, fitTissue, fitPlacement }: FitRequest, progress: (f: number) => void, retry?: FitRetry): VoiceFit {
  checkFitOptions(fitTissue, fitPlacement);
  checkFitClips(clips, basis.kana);
  const refs = clips.map(reference);
  // Try again can change just the refinement. Compare the entire starting
  // voice and exact inputs to the loss, in order. The same pitch alone says
  // nothing about the harmonic levels. Never keep a clip or a PCM view.
  const observations = retry
    ? JSON.stringify([basis, refs.map(({ vowel, hz, levels }, i) => [vowel, clips[i].rate, hz, ...levels])])
    : undefined;
  const previous = retry?.module === module ? retry.plain : undefined;
  const saved = previous && previous.observations === observations ? previous : undefined;
  const plain = basis.tissue === 1 ? saved : undefined;
  // A fresh worker still checks the input. Avoid instantiating the engine
  // when all trials can be replayed from this dialog's scalar errors.
  let probe: ReturnType<typeof vowelProbe> | undefined;
  // All synthesized trials share one rate. Keep their FFT scratch local to
  // this search, separate from recordings and the dialog's retry state.
  let buffers: ReturnType<typeof spectrumBuffers> | undefined;
  const initial = voiceDials(basis);
  const start = { ...initial.body, ...initial.source };
  const evaluate = (dials: VoiceDials, penalty = 0, limit = Infinity) => {
    let sum = 0;
    for (const { vowel, hz, levels } of refs) {
      // All remaining squared errors are nonnegative. Skip the expensive
      // renders once even a perfect match on every remaining vowel loses.
      if (sum / refs.length + penalty >= limit) return Infinity;
      const pcm = (probe ??= vowelProbe(module, basis))(dials, vowel, hz, basis.tissue === 1 ? "fit" : false);
      if (!pcm) return Infinity;
      const trial = harmonics(pcm, hz, buffers ??= spectrumBuffers(PROBE_RATE));
      let distance = 0;
      for (let i = 0; i < levels.length; i++) distance += (trial[i] - levels[i]) ** 2;
      sum += distance / levels.length;
    }
    return sum / refs.length;
  };

  // The tissue search already saves its ordinary pass. Remember only
  // the two optional grids, or the ordinary trials for the pulse source.
  // Early exits depend on the exact cutoff, so include it in the key.
  const trials = { ...saved?.trials };
  const replay = (dials: VoiceDials, penalty = 0, limit = Infinity) => {
    if (!observations) return evaluate(dials, penalty, limit);
    const key = JSON.stringify([dials, penalty, limit]);
    return trials[key] ??= evaluate(dials, penalty, limit);
  };
  const loss = basis.tissue === 1 ? evaluate : replay;
  const original = plain?.original ?? loss(initial);
  if (!Number.isFinite(original)) throw new Error("No steady simulated vowel at the reference pitch");
  let best = plain?.dials ?? initial, cost = original, error = plain?.error ?? original;
  const passes = plain ? [] : [1, 0.5];
  const additional = fitTissue === true && basis.tissue === 1 ? tissueAxes : [];
  const placement = fitPlacement === true && basis.tissue === 1 ? placementSteps(basis.source) : [];
  let done = plain ? 0 : 1;
  const total = done + axes.length * 2 * passes.length + additional.length * 2 + placement.length;
  if (done || !total) progress(total ? done / total : 1);
  for (const scale of passes) {
    for (const [key, step, min, max] of axes) {
      // Compare both directions from the same point. Keep the starting
      // settings on ties. The regularizer does not enter the reported RMS.
      const centre = { ...best.body, ...best.source };
      for (const sign of [-1, 1]) {
        const v = Math.max(min, Math.min(max, Math.round(100 * (centre[key] + sign * step * scale)) / 100));
        if (v !== centre[key]) {
          const values = { ...centre, [key]: v };
          const { size, throat, thickness, tube, fossa, tension, brightness, breathiness } = values;
          const dials = { body: { size, throat, thickness, tube, fossa }, source: { tension, brightness, breathiness } };
          let penalty = 0;
          for (const [k, unit] of axes) penalty += ((values[k] - start[k]) / unit) ** 2;
          penalty = 1.5 * penalty / refs.length;
          const e = loss(dials, penalty, cost);
          const target = e + penalty;
          if (target < cost) {
            best = dials;
            error = e;
            cost = target;
          }
        }
        progress(++done / total);
      }
    }
  }
  // Keep the unrounded error before the optional pass. The two versions
  // must compare the same candidates, even at the 0.001 dB threshold.
  const checkpoint = observations ? { observations, dials: structuredClone(best), original, error, trials } : undefined;
  // Every point in the grid starts from the same plain fit. Apply the
  // display threshold against that fit, not against an earlier grid point.
  const centre = best, plainError = error;
  for (const patch of placement) {
    const candidate = { body: centre.body, source: { ...centre.source, ...patch } };
    const e = replay(candidate, 0, error);
    if (e < error && Math.sqrt(plainError) - Math.sqrt(e) >= 0.001) {
      best = candidate;
      error = e;
    }
    progress(++done / total);
  }
  for (const [key, step, min, max] of additional) {
    const centre = basis.source[key] ?? 1;
    for (const sign of [-1, 1]) {
      const value = Math.max(min, Math.min(max, Math.round(100 * (centre + sign * step)) / 100));
      if (value !== centre) {
        const candidate = { body: best.body, source: { ...best.source, [key]: value } };
        const e = replay(candidate, 0, error);
        // Ignore differences smaller than the displayed precision (0.001 dB).
        if (Math.sqrt(error) - Math.sqrt(e) >= 0.001) {
          best = candidate;
          error = e;
        }
      }
      progress(++done / total);
    }
  }
  if (retry) {
    retry.module = module;
    retry.plain = checkpoint;
  }
  return { dials: best, before: Math.sqrt(original), after: Math.sqrt(error), pitches: refs.map(({ vowel, hz }) => ({ vowel, hz })) };
}
