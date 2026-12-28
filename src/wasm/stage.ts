/** Order shared with the native Stage controls. The mic switch is separate from Beatbox's mic. */
export const STAGE_KEYS = [
  "motion", "lean", "neck", "pelvis", "knees", "arms", "toes", "brace", "recline", "mass", "atlas",
  "mic", "micX", "micY", "micZ", "micWidth",
] as const;
export type StageDial = Exclude<(typeof STAGE_KEYS)[number], "mic">;
export type Stage = Record<StageDial, number> & { mic: boolean };

export const DEFAULT_STAGE: Stage = {
  motion: 1, lean: 0, neck: 0, pelvis: 0, knees: 0, arms: 0, toes: 0.5, brace: 0.5, recline: 0, mass: 1, atlas: 0.5,
  mic: false, micX: 0, micY: 0.5, micZ: 0, micWidth: 0.17,
};

/** Fractions, degrees and metres. The origin is the mouth, +X right, +Y forward, +Z up. */
export const STAGE_LIMITS: Record<StageDial, readonly [number, number]> = {
  motion: [0, 1], lean: [-20, 30], neck: [-30, 30], pelvis: [-15, 15], knees: [0, 45],
  arms: [0, 150], toes: [0, 1], brace: [0, 1], recline: [0, 90], mass: [0.6, 1.6], atlas: [0, 1],
  micX: [-3, 3], micY: [-3, 3], micZ: [-2, 2], micWidth: [0, 0.4],
};

export function patchStage(current: Stage, patch: Partial<Stage>): Stage {
  const next = { ...current };
  if (typeof patch.mic === "boolean") next.mic = patch.mic;
  for (const key of STAGE_KEYS) {
    if (key === "mic") continue;
    const value = patch[key];
    if (value === undefined || !Number.isFinite(value)) continue;
    const [min, max] = STAGE_LIMITS[key];
    next[key] = Math.min(max, Math.max(min, value));
  }
  return next;
}
