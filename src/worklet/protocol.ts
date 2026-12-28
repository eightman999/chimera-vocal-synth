/** Messages between the main thread and the CHIMERA AudioWorklet. */
import type { Stage } from "../wasm/stage.ts";
import type { HumanArtic } from "../wasm/types.ts";
import type { VoiceSource, VoiceTelemetry } from "../wasm/types.ts";
import type { Segment, PlannedSegment } from "../wasm/types.ts";
import type { Gesture } from "../wasm/types.ts";
import type { CreatureTelemetry } from "../wasm/types.ts";
import type { BeatStep, BodyMix } from "../wasm/types.ts";

export interface PhraseMsg {
  segments: Segment[];
  intonation?: "statement" | "question" | "flat";
  pause?: number;
}

export type BodyName = "male" | "female" | "child";

/** The reference order matches VowelProfile::ALL. It never chooses a voice. */
export const VOWEL_PROFILES = ["Mean", "Soprano", "Mezzo", "Tenor", "Baritone"] as const;
export type VowelProfile = (typeof VOWEL_PROFILES)[number];

export type ToWorklet =
  | { type: "body"; body: BodyMix }
  | { type: "artic"; values: Partial<HumanArtic>; tipFree?: boolean }
  | { type: "stage"; values: Stage }
  | { type: "vowelDynamics"; amount: number; profile: VowelProfile }
  | { type: "bodyMass"; rows: Float64Array }
  | { type: "source"; values: Partial<VoiceSource> }
  | { type: "gate"; level: number }
  | { type: "telemetry"; enabled: boolean }
  /** Send samples of the two folds only while viewing Balance. */
  | { type: "foldScope"; enabled: boolean }
  | { type: "breathScope"; enabled: boolean }
  /** gestures planned on the main thread with times relative to "now" (the worklet adds its clock) */
  | { type: "schedule"; gestures: Gesture[]; segments: PlannedSegment[]; end: number; id: number; replace: boolean; lead?: number }
  | { type: "stopSpeech" }
  /** switch the active voice: "human" or a creature id */
  | { type: "creature"; id: string; params?: Record<string, number> }
  | { type: "cparams"; values: Record<string, number> }
  | { type: "call"; id: string; pitch?: number; amp?: number }
  | { type: "stopCall" }
  /** beatbox sequencer: any subset of its state */
  | { type: "beat"; steps?: (BeatStep | null)[]; bpm?: number; swing?: number; playing?: boolean; preset?: string | null }
  /** end the open-ended gestures with this tag now (a sung note released) */
  | { type: "release"; tag: number }
  /** the vibrato depth (cents) of sung notes already scheduled */
  | { type: "sungVibrato"; cents: number }
  /** play one beatbox sound as soon as the mouth can make it */
  | { type: "beatHit"; id: string; note?: number; accent?: number };

export interface TelemetryMessage {
  type: "telemetry";
  t: VoiceTelemetry;
  /** fraction of the render-quantum budget used by the engine (smoothed) */
  load: number;
  body: BodyMix;
  nPh: number;
  nOr: number;
  /** beatbox step under the playhead (−1 when the sequencer is stopped) */
  beatStep: number;
  /** Outward displacement in reference mm per quantum, lower L/R then upper L/R. */
  foldMotion?: Float32Array;
  /** Lateral scale of the lower pharynx after mechanical relaxation. */
  pharynxWidth?: number;
  /** Rib and abdominal excursions (VC), diaphragm and pressure trim (cm H₂O). */
  breathMotion?: Float32Array;
  /** Centre of pressure, ribs, front/back diaphragm, viscera (m), larynx (cm), pressure (cm H₂O), toes (N). */
  stageMotion?: Float32Array;
}

export interface PlannedMessage {
  type: "planned";
  id: number;
  t0: number;
  end: number;
  segments: PlannedSegment[];
}

export interface CreatureTelemetryMessage {
  type: "ctelemetry";
  t: CreatureTelemetry;
  load: number;
}

export type FromWorklet =
  | { type: "ready"; sampleRate: number; body: BodyMix; nPh: number; nOr: number; creature: string }
  | TelemetryMessage
  | CreatureTelemetryMessage
  | PlannedMessage
  | { type: "error"; message: string };
