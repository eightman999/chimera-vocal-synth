/**
 * The continuous body (see `BodyMix` in the engine): the page's twin of its weights, so the UI can
 * blend the few per-body things it keeps itself (default pitch, vowel chart, keyboard range).
 */
import type { BodyMix } from "../wasm/types.ts";
import type { BodyName } from "../worklet/protocol.ts";

export type { BodyMix };

/** Source controls that travel with a person, shared by voice types and settings files. */
export const TYPE_KEYS = ["pressure", "tension", "breathiness", "brightness", "roughness", "fry", "cheeks", "falsetto", "growl"] as const;

export const PRESETS: Record<BodyName, BodyMix> = {
  male: { female: 0, child: 0 },
  female: { female: 1, child: 0 },
  child: { female: 0, child: 1 },
};

export const PRESET_LABEL: Record<BodyName, string> = { male: "Adult male", female: "Adult female", child: "Child" };

const clamp01 = (x: number) => (Number.isFinite(x) ? Math.min(1, Math.max(0, x)) : 0);

/** Weights of male, female and child (as the engine computes them; they sum to 1). */
export function bodyWeights(b: BodyMix): [BodyName, number][] {
  const f = clamp01(b.female), c = clamp01(b.child);
  return [
    ["male", (1 - c) * (1 - f)],
    ["female", (1 - c) * f],
    ["child", c],
  ];
}

/** The preset this body is exactly, or null. */
export function presetOf(b: BodyMix): BodyName | null {
  return bodyWeights(b).find(([, w]) => w === 1)?.[0] ?? null;
}

/** The preset with the largest weight (for things that stay per preset, like the keyboard's octave). */
export function nearestBody(b: BodyMix): BodyName {
  return bodyWeights(b).reduce((best, x) => (x[1] > best[1] ? x : best))[0];
}

export function sameBody(a: BodyMix | null | undefined, b: BodyMix | null | undefined): boolean {
  return !!a && !!b && bodyKey(a) === bodyKey(b);
}

/** One person's build on top of the mix (the engine's `BodyTraits`), and its default. */
export type Build = Required<Omit<BodyMix, "female" | "child">>;
const AVERAGE: Build = { size: 1, throat: 1, folds: 1, sinuses: 0, low: 0, high: 0, thickness: 1, tube: 1, fossa: 1, take: 0 };

export const buildOf = (b: BodyMix): Build => ({
  size: b.size ?? AVERAGE.size, throat: b.throat ?? AVERAGE.throat, folds: b.folds ?? AVERAGE.folds,
  sinuses: b.sinuses ?? AVERAGE.sinuses, low: b.low ?? AVERAGE.low, high: b.high ?? AVERAGE.high,
  thickness: b.thickness ?? AVERAGE.thickness, tube: b.tube ?? AVERAGE.tube, fossa: b.fossa ?? AVERAGE.fossa, take: b.take ?? AVERAGE.take,
});

export const bodyKey = (b: BodyMix) => [b.female, b.child, ...Object.values(buildOf(b))].join();

/** A per-preset quantity blended by the body's weights (geometrically: pitches, frequencies). */
export function blendLog(b: BodyMix, of: Record<BodyName, number>): number {
  const p = presetOf(b);
  if (p) return of[p];
  return Math.exp(bodyWeights(b).reduce((s, [n, w]) => s + w * Math.log(of[n]), 0));
}

/** Default pitch: the presets' (as the engine's `default_f0`), blended geometrically in between; longer folds speak lower. */
export const defaultF0 = (b: BodyMix) => blendLog(b, { male: 110, female: 205, child: 260 }) / buildOf(b).folds;

/** The presets' comfortable ranges (MIDI, lowest and highest), as the engine's bodies have them. */
const RANGE: Record<BodyName, [number, number]> = { male: [45, 64], female: [55, 73], child: [58, 75] };

/** The notes this person sings with ease: as set, or as the mix and the folds give (the engine's `BodyMix::range`). */
export function rangeOf(b: BodyMix): [number, number] {
  const { folds, low, high } = buildOf(b);
  const own = (i: 0 | 1) => bodyWeights(b).reduce((s, [n, w]) => s + w * RANGE[n][i], 0) - 12 * Math.log2(folds);
  const lo = low || own(0);
  return [lo, Math.max(high || own(1), lo + 5)];
}

/** "Adult female", or the blend's shares: "Male 40 · Female 30 · Child 30 %". */
export function bodyLabel(b: BodyMix): string {
  const p = presetOf(b);
  if (p) return PRESET_LABEL[p];
  const parts = bodyWeights(b)
    .filter(([, w]) => w > 0.005)
    .map(([n, w]) => `${n[0].toUpperCase()}${n.slice(1)} ${Math.round(w * 100)}`);
  return `${parts.join(" · ")} %`;
}
