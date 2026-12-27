/** A portable person is a subset of the CLI's notes JSON. No pitch,
 * performance style, score, microphone data or fit statistics travel with it. */
import type { BodyMix, VoiceSource } from "../wasm/types.ts";
import { buildOf, TYPE_KEYS } from "./body.ts";

type Tone = Pick<VoiceSource, typeof TYPE_KEYS[number]>;
type Life = Pick<VoiceSource, "strain" | "raw" | "inhale">;
type Attack = Pick<VoiceSource, "onset" | "chest">;
export type VoiceSettings = Life & { voice?: string; body: Required<BodyMix>; source: Tone & Attack };

export function voiceSettings({ voiceType, body, source, onset, chest, strain, raw, inhale }: Life & Attack & {
  voiceType?: string;
  body: BodyMix;
  source: Tone;
}): VoiceSettings {
  const tone = Object.fromEntries(TYPE_KEYS.map((k) => [k, source[k]])) as Tone;
  return {
    ...(voiceType && { voice: voiceType }),
    body: { female: body.female, child: body.child, ...buildOf(body) },
    source: { ...tone, onset, chest },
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
  return {
    ...(voice && { voice }),
    body: {
      female: read(body, "female"), child: read(body, "child"), low, high,
      size: read(body, "size", 0.8, 1.2), throat: read(body, "throat", 0.8, 1.25),
      folds: read(body, "folds", 0.6, 1.5), sinuses: read(body, "sinuses"),
      thickness: read(body, "thickness", 0.7, 1.3), tube: read(body, "tube", 0.85, 1.15),
      fossa: read(body, "fossa", 0.8, 1.2), take: read(body, "take", 0, 99, true),
    },
    source: { ...tone, onset: read(source, "onset", -1, 1), chest: read(source, "chest") },
    strain: read(data, "strain"), raw: read(data, "raw"), inhale: read(data, "inhale"),
  };
}
