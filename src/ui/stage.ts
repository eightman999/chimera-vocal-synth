import { DEFAULT_STAGE, type Stage, type StageDial } from "../wasm/stage.ts";

type Dial = readonly [key: StageDial, label: string, unit: "m" | "°" | "%"];

export const MIC_DIALS: Dial[] = [
  ["micX", "Right +", "m"],
  ["micY", "Front +", "m"],
  ["micZ", "Above +", "m"],
  ["micWidth", "Mic spacing", "m"],
];
export const BODY_DIALS: Dial[] = [
  ["motion", "Coupling", "%"],
  ["lean", "Lean forward", "°"],
  ["neck", "Chin up", "°"],
  ["pelvis", "Pelvis forward", "°"],
  ["knees", "Knee bend", "°"],
  ["arms", "Arm raise", "°"],
  ["toes", "Big toe support", "%"],
  ["brace", "Abdominal brace", "%"],
  ["recline", "Recline", "°"],
  ["mass", "Body load", "%"],
  ["atlas", "Atlas mix", "%"],
];

/** Reset one bank without losing the settings being auditioned in the other. */
export function stageReset(body: boolean): Partial<Stage> {
  const patch: Partial<Stage> = body ? {} : { mic: DEFAULT_STAGE.mic };
  for (const [key] of body ? BODY_DIALS : MIC_DIALS) patch[key] = DEFAULT_STAGE[key];
  return patch;
}

// Top view, from the singer's side. Leave room for labels and the capsules at either limit.
export const MAP_SIZE = 256;
export const PER_METRE = 34;
export function micAt(u: number, v: number): Pick<Stage, "micX" | "micY"> {
  const metres = (offset: number) => Math.round(offset * MAP_SIZE / PER_METRE * 100) / 100;
  return { micX: metres(u - 0.5), micY: metres(0.5 - v) };
}
