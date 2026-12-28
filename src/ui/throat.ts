/** Approximate the paired MRI changes in Mainka et al. (2015), PLOS ONE,
 * doi:10.1371/journal.pone.0132241.s001 (CC BY 4.0). Derivation and
 * limitations in docs/whole-body.md. These are opt-in static reference
 * poses. Never infer the singer's technique, build, or sex from them. */
import { ARTIC_SPECS, NEUTRAL, type HumanFrame } from "../wasm/engine.ts";
import type { VoiceModel } from "./analysis.ts";
import { LARYNX_HEIGHT, PHARYNX_WIDTH, type FoldMechanics } from "./voiceSettings.ts";

export type Throat = Pick<FoldMechanics, "larynxHeight" | "pharynxWidth">;
export const REFERENCES = [
  { name: "Lower", group: "13 singers", deltaMm: -7.833846, ratio: 1.2186848 },
  { name: "Higher", group: "Singer 12", deltaMm: 7.8, ratio: 1.0192778 },
] as const;

const clamp = (x: number, range: { min: number; max: number }) => Math.min(range.max, Math.max(range.min, x));

// Proxy for the cross section 30 slices above the epilarynx outlet.
// Use distance along the tract. Vertical height would cut a tilted tube.
function section(f: HumanFrame, scale: number) {
  const grid = f.grid;
  const x = grid[0].s + 0.9765 * scale;
  const i = grid.findIndex(p => p.s >= x);
  if (i <= 0) return 0;
  const a = grid[i - 1], b = grid[i];
  if (a.region !== 1 || b.region !== 1 || b.s <= a.s) return 0;
  return a.area + (b.area - a.area) * ((x - a.s) / (b.s - a.s));
}

/** Project a paired height change and a mean of area ratios onto two
 * existing shape controls. Scale reference lengths to the chosen body.
 * The sagittal contour changes with height. At that new height the
 * section is affine in width, including the taper and interpolation.
 * Measure its actual two endpoints, then invert once per button. */
export function throatPose(m: VoiceModel, target: { deltaMm: number; ratio: number }, vowels = "aeiou") {
  const scale = m.bodyParams.scale;
  const larynxHeight = clamp(target.deltaMm / 10, LARYNX_HEIGHT);
  const { min, max } = PHARYNX_WIDTH;
  let lo = 0, hi = 0, height = 0;
  for (const ipa of vowels) {
    const vowel = m.vowels.find(v => v.ipa === ipa);
    if (!vowel) return;
    const a = { ...NEUTRAL, ...vowel.artic };
    const b = { ...a, larynx: clamp(a.larynx + larynxHeight, ARTIC_SPECS.larynx) };
    const base = m.frame(a, 1);
    const area = section(base, scale);
    const narrow = m.frame(b, min);
    const wide = m.frame(b, max);
    if (!(area > 0)) return;
    lo += section(narrow, scale) / area;
    hi += section(wide, scale) / area;
    height += (wide.glottis.y - base.glottis.y) * 10;
  }
  if (!(hi > lo)) return;
  const t = Math.min(1, Math.max(0, (target.ratio * vowels.length - lo) / (hi - lo)));
  const pharynxWidth = min + t * (max - min);
  return {
    shape: { larynxHeight, pharynxWidth },
    mm: height / vowels.length,
    ratio: (lo + t * (hi - lo)) / vowels.length,
  };
}
