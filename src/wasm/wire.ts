/**
 * The engine's binary gesture records (layout version 14, crates/chimera-wasm/src/lib.rs): how
 * gestures cross into the wasm engine on the audio thread, where JSON and TextEncoder are out of
 * reach. 296 little-endian bytes per gesture; NaN marks an absent value.
 */
import type { BodyMix, Gesture, HumanArtic, VoiceSource } from "./types.ts";

import { STAGE_KEYS, type Stage } from "./stage.ts";

export const LAYOUT_VERSION = 14;
export const VALUE_SLOTS = 40;
export const GESTURE_RECORD = 296;

/** Source patch slots, in engine_set_source order. */
export const SOURCE_KEYS = ["f0", "glide", "pressure", "breathiness", "tension", "fry", "roughness", "vibratoDepth", "vibratoRate", "drift", "voiced", "brightness", "lungs", "lungSupport", "vibratoPulse", "natural", "cheeks", "falsetto", "growl", "strain", "raw", "inhale", "onset", "chest", "tissue", "upperMass", "foldCoupling", "foldDamping", "restGap", "foldAsymmetry", "abdomen", "larynxHeight", "pharynxWidth"];

/** Control keys in the engine's order: the 17 articulators, then the source channels. */
export const CONTROL_KEYS = [
  "jaw", "tbX", "tbY", "ttX", "ttY", "ttCurl", "root", "lipAp", "lipProt", "lipWidth", "labiodental", "velum", "larynx", "epilarynx", "ventricular", "lateral", "dorsum",
  "abduction", "closure", "breath", "f0", "vibrato", "register", "vibratoRate",
] as const;
const KEY_INDEX: Record<string, number> = Object.fromEntries(CONTROL_KEYS.map((k, i) => [k, i]));
const LABEL_CAP = 24;
/** The label's byte offset in a record: after the head and the targets. */
const LABEL_AT = 64 + 8 * CONTROL_KEYS.length;
const VIBRATO_SCALE_AT = GESTURE_RECORD - 8;
const RING_BASE_AT = VIBRATO_SCALE_AT - 4;

/** UTF-8 encode (no TextEncoder in the AudioWorkletGlobalScope). */
export function utf8(s: string): number[] {
  const out: number[] = [];
  for (const ch of s) {
    const c = ch.codePointAt(0)!;
    if (c < 0x80) out.push(c);
    else if (c < 0x800) out.push(0xc0 | (c >> 6), 0x80 | (c & 63));
    else if (c < 0x10000) out.push(0xe0 | (c >> 12), 0x80 | ((c >> 6) & 63), 0x80 | (c & 63));
    else out.push(0xf0 | (c >> 18), 0x80 | ((c >> 12) & 63), 0x80 | ((c >> 6) & 63), 0x80 | (c & 63));
  }
  return out;
}

/** UTF-8 decode (no TextDecoder in the AudioWorkletGlobalScope). */
export function fromUtf8(b: Uint8Array): string {
  let s = "";
  for (let i = 0; i < b.length; ) {
    const c = b[i];
    let cp: number;
    if (c < 0x80) (cp = c), (i += 1);
    else if (c < 0xe0) (cp = ((c & 31) << 6) | (b[i + 1] & 63)), (i += 2);
    else if (c < 0xf0) (cp = ((c & 15) << 12) | ((b[i + 1] & 63) << 6) | (b[i + 2] & 63)), (i += 3);
    else (cp = ((c & 7) << 18) | ((b[i + 1] & 63) << 12) | ((b[i + 2] & 63) << 6) | (b[i + 3] & 63)), (i += 4);
    s += String.fromCodePoint(cp);
  }
  return s;
}

/** An engine instance's exports (crates/chimera-wasm), as the worklet holds them. */
export type EngineExports = { memory: WebAssembly.Memory } & Record<string, (...a: number[]) => number>;

/** Keep the live instrument and offline vowel trials on the same C ABI. */
export function setBody(x: EngineExports, h: number, b: BodyMix): void {
  x.engine_set_body(h, b.female, b.child, b.size ?? NaN, b.throat ?? NaN, b.folds ?? NaN, b.sinuses ?? NaN,
    b.low ?? NaN, b.high ?? NaN, b.thickness ?? NaN, b.tube ?? NaN, b.fossa ?? NaN, b.take ?? NaN);
}

/** Independent of the voice patch and gesture layout. The worklet sends a complete position. */
export function setStage(x: EngineExports, h: number, stage: Stage): void {
  const values = new Float64Array(x.memory.buffer, x.engine_values(h), STAGE_KEYS.length);
  for (let i = 0; i < STAGE_KEYS.length; i++) values[i] = Number(stage[STAGE_KEYS[i]]);
  x.engine_set_stage(h);
}

/** Only the first 17 control slots are articulators. NaN leaves a slot alone. */
export function setArtic(x: EngineExports, h: number, pose: Partial<HumanArtic>, tipFree?: boolean): void {
  const values = new Float64Array(x.memory.buffer, x.engine_values(h), VALUE_SLOTS).fill(NaN);
  for (const [key, value] of Object.entries(pose)) {
    const i = KEY_INDEX[key];
    if (i < 17 && typeof value === "number") values[i] = value;
  }
  x.engine_set_artic(h, tipFree === undefined ? 2 : tipFree ? 1 : 0);
}

export function setSource(x: EngineExports, h: number, source: Partial<VoiceSource>): void {
  const values = new Float64Array(x.memory.buffer, x.engine_values(h), VALUE_SLOTS).fill(NaN);
  for (const [key, value] of Object.entries(source)) {
    const i = SOURCE_KEYS.indexOf(key);
    if (i >= 0) values[i] = Number(value);
  }
  x.engine_set_source(h);
}

/** The records the engine's record area holds (`MAX_SCHEDULE` in `crates/chimera/src/engine.rs`). */
export const MAX_SCHEDULE = 4000;

/**
 * Schedule a plan's next piece through the engine's record area: a record area's worth from `p.i`,
 * no more than the score has room for; once it's full the rest is counted as dropped at once (it
 * would be encoded only to be dropped). The plan lands `lead` after the voice clock, and only a
 * replacing piece clears what was there. Returns the offset (the plan's time 0 on the voice clock).
 */
export function schedulePiece(x: EngineExports, h: number, p: { gestures: readonly Gesture[]; i: number }, lead: number, replace: boolean): number {
  // a replacing piece has the whole score
  const room = replace ? MAX_SCHEDULE : x.engine_score_room(h);
  const n = writeGestures(x.memory.buffer, x.engine_records(h), p.gestures, Math.min(MAX_SCHEDULE, room), p.i);
  const off = x.engine_schedule(h, n, lead, replace ? 1 : 0);
  p.i += n;
  if (p.i < p.gestures.length && x.engine_score_room(h) === 0) {
    x.engine_refuse(h, p.gestures.length - p.i);
    p.i = p.gestures.length;
  }
  return off;
}

/**
 * Schedule a whole plan, a piece at a time (`schedulePiece`). The clock doesn't move between the
 * calls, so every piece gets the same offset, and only the first replaces (an empty plan still
 * does, so one call at least). The worklet sends a piece a render quantum instead. Returns the
 * offset.
 */
export function scheduleRecords(x: EngineExports, h: number, gestures: readonly Gesture[], lead: number, replace: boolean): number {
  const p = { gestures, i: 0 };
  const off = schedulePiece(x, h, p, lead, replace);
  while (p.i < gestures.length) schedulePiece(x, h, p, lead, false);
  return off;
}

/**
 * Write gestures from index `from` as records at byte offset `at` of `buf` (as many as fit in
 * `max`). Returns the count written.
 */
export function writeGestures(buf: ArrayBuffer, at: number, gestures: readonly Gesture[], max: number, from = 0): number {
  const n = Math.max(0, Math.min(gestures.length - from, max));
  const dv = new DataView(buf, at, n * GESTURE_RECORD);
  const bytes = new Uint8Array(buf, at, n * GESTURE_RECORD);
  for (let i = 0; i < n; i++) {
    const g = gestures[from + i];
    const o = i * GESTURE_RECORD;
    const head = [g.t0, g.t1, g.rampIn, g.rampOut, g.strength, g.speed ?? NaN, g.releaseHold ?? NaN, g.tag ?? NaN];
    for (let j = 0; j < 8; j++) dv.setFloat64(o + j * 8, head[j], true);
    for (let k = 0; k < CONTROL_KEYS.length; k++) dv.setFloat64(o + 64 + k * 8, NaN, true);
    for (const [key, value] of Object.entries(g.targets)) {
      const k = KEY_INDEX[key];
      if (k !== undefined && value !== undefined) dv.setFloat64(o + 64 + k * 8, value, true);
    }
    dv.setFloat64(o + VIBRATO_SCALE_AT, g.vibratoScale ?? NaN, true);
    dv.setFloat32(o + RING_BASE_AT, g.ringBase ?? 0, true);
    if (g.label === undefined) bytes[o + LABEL_AT] = 255;
    else {
      let b = utf8(g.label);
      if (b.length > LABEL_CAP) {
        // cut at a character boundary (continuation bytes are 10xxxxxx)
        let n = LABEL_CAP;
        while (n > 0 && (b[n] & 0xc0) === 0x80) n--;
        b = b.slice(0, n);
      }
      bytes[o + LABEL_AT] = b.length;
      bytes.set(b, o + LABEL_AT + 1);
    }
  }
  return n;
}

export const STEP_RECORD = 48;

/** A beatbox pattern step as the engine takes it. */
export interface BeatStepRecord {
  id: string;
  note?: number;
  accent?: number;
}

/** The longest beat pattern the engine plays (`MAX_BEAT_STEPS` in `phonetics/beatbox.rs`). */
export const MAX_BEAT_STEPS = 256;

/** Write beat steps (null: rest) as 48-byte records at byte offset `at`. Returns the count written. */
export function writeSteps(buf: ArrayBuffer, at: number, steps: readonly (BeatStepRecord | null)[], max = MAX_BEAT_STEPS): number {
  const n = Math.min(steps.length, max);
  const dv = new DataView(buf, at, n * STEP_RECORD);
  const bytes = new Uint8Array(buf, at, n * STEP_RECORD);
  for (let i = 0; i < n; i++) {
    const s = steps[i];
    const o = i * STEP_RECORD;
    if (!s) {
      bytes[o] = 255;
      continue;
    }
    const b = utf8(s.id).slice(0, LABEL_CAP);
    bytes[o] = b.length;
    bytes.set(b, o + 1);
    dv.setFloat64(o + 32, s.note ?? NaN, true);
    dv.setFloat64(o + 40, s.accent ?? NaN, true);
  }
  return n;
}
