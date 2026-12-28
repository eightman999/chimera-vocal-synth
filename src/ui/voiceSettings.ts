/** A portable person is a subset of the CLI's notes JSON. No pitch,
 * performance style, score, microphone data or fit statistics travel with it. */
import type { BodyMix, VoiceSource } from "../wasm/types.ts";
import { buildOf, TYPE_KEYS } from "./body.ts";

export const FIT_MECHANICS = [
  { key: "upperMass", label: "Mass", min: 0.8, max: 1.2, help: "Mass of the upper edge of the vocal folds." },
  { key: "foldCoupling", label: "Coupling", min: 0.8, max: 1.2, help: "Spring stiffness between the upper and lower edges." },
  { key: "foldDamping", label: "Damping", min: 0.8, max: 1.2, help: "Viscous damping of the vibrating tissue." },
  { key: "restGap", label: "Rest gap", min: 0.7, max: 1.3, help: "Opening between the vocal folds at rest." },
] as const;
export const ASYMMETRY = {
  key: "foldAsymmetry", label: "Asymmetry", min: 0, max: 0.12,
  help: "Tension shifts in opposite directions by 0–12% per fold. Mass scales inversely. Zero keeps both sides equal.",
} as const;
export const ABDOMEN = {
  key: "abdomen", label: "Abdomen", min: 0.14, max: 0.55,
  help: "Share of passive breathing volume change carried by the abdomen. Turn up Lungs and Natural to hear it.",
} as const;
export const LARYNX_HEIGHT = {
  key: "larynxHeight", label: "Larynx", min: -0.8, max: 0.8,
  help: "Raise (+) or lower (−) the resting larynx in reference millimetres. The singer still moves it for each sound.",
} as const;
export const PHARYNX_WIDTH = {
  key: "pharynxWidth", label: "Pharynx", min: 0.75, max: 1.30,
  help: "Width of the lower throat just above the larynx. 100% is neutral. Ring adjusts the narrower tube below it.",
} as const;
export const MECHANICS = [...FIT_MECHANICS, ASYMMETRY, ABDOMEN, LARYNX_HEIGHT, PHARYNX_WIDTH] as const;
export const FIT_DIALS = [...FIT_MECHANICS, LARYNX_HEIGHT, PHARYNX_WIDTH] as const;
export type FoldMechanics = Pick<VoiceSource, typeof MECHANICS[number]["key"]>;
export const DEFAULT_MECHANICS: FoldMechanics = { upperMass: 1, foldCoupling: 1, foldDamping: 1, restGap: 1, foldAsymmetry: 0, abdomen: 0.35, larynxHeight: 0, pharynxWidth: 1 };

/** Apply and undo only the dials the vowel search can change. */
export function fittedMechanics(
  current: FoldMechanics,
  source: FoldMechanics,
  dials: readonly (typeof FIT_DIALS)[number][] = FIT_MECHANICS,
): FoldMechanics {
  const fitted = foldMechanics(source);
  const next = { ...current };
  for (const { key } of dials) next[key] = fitted[key];
  return next;
}

/** A missing dial in an older file keeps the neutral model. Only local
 * session recovery tolerates a broken value, never an imported voice. */
export function foldMechanics(source: unknown, recover = false): FoldMechanics {
  const out = { ...DEFAULT_MECHANICS };
  for (const { key, min, max } of MECHANICS) {
    if (!source || typeof source !== "object" || !Object.hasOwn(source, key)) continue;
    const value = (source as Record<string, unknown>)[key];
    if (typeof value === "number" && value >= min && value <= max) out[key] = value;
    else if (!recover) throw new Error(`Invalid voice setting: ${key}`);
  }
  return out;
}

type Tone = Pick<VoiceSource, typeof TYPE_KEYS[number]>;
type Life = Pick<VoiceSource, "strain" | "raw" | "inhale">;
type Folds = Pick<VoiceSource, "onset" | "chest" | "tissue">;
export type VoiceSettings = Life & { voice?: string; body: Required<BodyMix>; source: Tone & Folds & FoldMechanics };

export function voiceSettings({ voiceType, body, source, onset, chest, tissue, strain, raw, inhale }: Life & Folds & {
  voiceType?: string;
  body: BodyMix;
  source: Tone & Partial<FoldMechanics>;
}): VoiceSettings {
  const tone = Object.fromEntries(TYPE_KEYS.map((k) => [k, source[k]])) as Tone;
  return {
    ...(voiceType && { voice: voiceType }),
    body: { female: body.female, child: body.child, ...buildOf(body) },
    source: { ...tone, onset, chest, tissue, ...foldMechanics(source) },
    strain, raw, inhale,
  };
}

export function readVoiceSettings(json: string, types: readonly { id: string }[] = []): VoiceSettings {
  const data = JSON.parse(json);
  // Check every field before changing any live control. A CLI file can
  // omit the range to have the folds determine it. Never spread file data.
  const read = (obj: unknown, key: string, min = 0, max = 1, integer = false) => {
    const value = obj && typeof obj === "object" && Object.hasOwn(obj, key) ? (obj as Record<string, unknown>)[key] : null;
    if (typeof value !== "number" || !Number.isFinite(value) || value < min || value > max || (integer && !Number.isInteger(value))) {
      throw new Error(`Invalid voice setting: ${key}`);
    }
    return value;
  };
  const { body, source, voice } = data;
  if (voice !== undefined && !types.some((t) => t.id === voice)) throw new Error("Unknown voice type");
  const low = body?.low === undefined ? 0 : read(body, "low", 0, 84, true);
  const high = body?.high === undefined ? 0 : read(body, "high", 0, 96, true);
  if ((low && low < 28) || (high && high < 33) || (low && high && high < low + 5)) throw new Error("Invalid range");
  const tone = Object.fromEntries(TYPE_KEYS.map((k) => [k, k === "pressure" ? read(source, k, 2, 22) : read(source, k)])) as Tone;
  // A complete voice saved before the switch uses the original pulse source,
  // even if the singer currently on screen has Tissue turned on.
  const tissue = source.tissue === undefined ? 0 : read(source, "tissue", 0, 1, true);
  return {
    ...(voice && { voice }),
    body: {
      female: read(body, "female"), child: read(body, "child"), low, high,
      size: read(body, "size", 0.8, 1.2), throat: read(body, "throat", 0.8, 1.25),
      folds: read(body, "folds", 0.6, 1.5), sinuses: read(body, "sinuses"),
      thickness: read(body, "thickness", 0.7, 1.3), tube: read(body, "tube", 0.85, 1.15),
      fossa: read(body, "fossa", 0.8, 1.2), take: read(body, "take", 0, 99, true),
    },
    source: { ...tone, onset: read(source, "onset", -1, 1), chest: read(source, "chest"), tissue, ...foldMechanics(source) },
    strain: read(data, "strain"), raw: read(data, "raw"), inhale: read(data, "inhale"),
  };
}
