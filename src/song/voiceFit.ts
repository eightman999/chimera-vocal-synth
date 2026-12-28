/** The vowel search runs away from the audio thread. No samples, filenames,
 * or frame-by-frame controls in a fit. */
import type { BodyMix, HumanArtic, VoiceSource } from "../wasm/types.ts";

export type Vowel = "a" | "i" | "u" | "e" | "o";
export const kanaVowels: Record<Vowel, string> = { a: "あ", i: "い", u: "う", e: "え", o: "お" };
export interface VowelClip {
  vowel: Vowel;
  pcm: Float32Array;
  rate: number;
}

/** A renamed recording of A cannot also be evidence for I. Compare only
 * the samples used for fitting, never names, estimated pitches or levels. */
export function checkFitClips(clips: readonly VowelClip[], kana = false): void {
  if (!clips.length) throw new Error("Choose at least one vowel.");
  if (clips.length > 5 || new Set(clips.map((c) => c.vowel)).size !== clips.length) {
    throw new Error("Choose one clip per vowel");
  }
  const label = (v: Vowel) => kana ? kanaVowels[v] : v.toUpperCase();
  for (let i = 1; i < clips.length; i++) {
    const { vowel, pcm, rate } = clips[i];
    for (let j = 0; j < i; j++) {
      const other = clips[j];
      if (rate !== other.rate || pcm.length !== other.pcm.length) continue;
      if (pcm.every((x, k) => x === other.pcm[k])) {
        throw new Error(`${label(vowel)}: same recording as ${label(other.vowel)}. Choose a different take.`);
      }
    }
  }
}

/** Hold everything else, including range, style and take, fixed. */
export interface VoiceBasis {
  body: BodyMix;
  source: Partial<VoiceSource>;
  artic?: Partial<HumanArtic>;
  tipFree?: boolean;
  /** Use Sing's kana front end for the reference vowels. */
  kana?: boolean;
  style: string;
  natural: number;
  openness: number;
  support: number;
  posture: number;
  register: number;
  pitchAdapt: number;
  nasal: number;
  lungs: number;
  strain: number;
  raw: number;
  onset: number;
  chest: number;
  tissue: number;
}

export interface VoiceDials {
  body: Required<Pick<BodyMix, "size" | "throat" | "thickness" | "tube" | "fossa">>;
  source: Pick<VoiceSource, "tension" | "breathiness" | "brightness"> &
    Partial<Pick<VoiceSource, "upperMass" | "foldCoupling" | "foldDamping" | "restGap" | "larynxHeight" | "pharynxWidth">>;
}

export interface VoiceFit {
  dials: VoiceDials;
  /** RMS difference in relative harmonic levels, dB. Lower is closer. */
  before: number;
  after: number;
  pitches: { vowel: Vowel; hz: number }[];
}

/** One dialog's completed first pass and exact trial errors. Never include it in the applied or saved voice.
 * The worker checks the freshly measured vowels before using these squared errors. */
export interface FitRetry {
  module?: WebAssembly.Module;
  plain?: { observations: string; dials: VoiceDials; original: number; error: number; trials?: Record<string, number> };
}

export interface FitRequest {
  module: WebAssembly.Module;
  basis: VoiceBasis;
  clips: VowelClip[];
  /** Opt in to a short second search when the pressure-driven source is on. */
  fitTissue?: boolean;
  /** Refine height and width instead of the four tissue multipliers. */
  fitPlacement?: boolean;
  plain?: FitRetry["plain"];
}

export function checkFitOptions(fitTissue = false, fitPlacement = false): void {
  if (fitTissue && fitPlacement) throw new Error("Choose either tissue or placement refinement.");
}

export type FitMessage =
  | { progress: number }
  | { problem: "vowel" | "simulation"; vowel?: Vowel }
  | { result: VoiceFit; plain?: FitRetry["plain"] };

// A few MB of compressed audio can decode to minutes of PCM. Check the
// container first. Close the media element and revoke the local URL on abort.
async function clipDuration(file: File, signal: AbortSignal): Promise<number> {
  const audio = new Audio();
  const url = URL.createObjectURL(file);
  let cancel: () => void;
  try {
    return await new Promise<number>((resolve) => {
      cancel = () => resolve(NaN);
      signal.addEventListener("abort", cancel, { once: true });
      audio.preload = "metadata";
      audio.onloadedmetadata = () => resolve(audio.duration);
      audio.onerror = cancel;
      audio.src = url;
    });
  } finally {
    signal.removeEventListener("abort", cancel!);
    audio.onerror = audio.onloadedmetadata = null;
    audio.removeAttribute("src");
    audio.load();
    URL.revokeObjectURL(url);
  }
}

/** Decode one short take at a time. A disconnected context never plays the
 * user's recording. Pick one channel instead of cancelling out-of-phase mics. */
async function decode(context: OfflineAudioContext, vowel: Vowel, file: File, signal: AbortSignal): Promise<VowelClip> {
  const label = vowel.toUpperCase();
  if (file.size > 8 * 1024 * 1024) throw new Error(`${label}: choose a clip under 8 MiB.`);
  const invalid = new Error(`${label}: could not decode this clip. Try a mono PCM WAV.`);
  const length = new Error(`${label}: choose 0.45–8 seconds of one vowel.`);
  const duration = await clipDuration(file, signal);
  signal.throwIfAborted();
  if (!Number.isFinite(duration)) throw invalid;
  if (duration < 0.44 || duration > 8.1) throw length; // allow container padding
  const bytes = await file.arrayBuffer();
  signal.throwIfAborted();
  let audio: AudioBuffer;
  try {
    audio = await context.decodeAudioData(bytes);
  } catch {
    throw invalid;
  }
  signal.throwIfAborted();
  if (audio.duration < 0.45 || audio.duration > 8) throw length;
  let best = -1, channel = 0;
  for (let i = 0; i < audio.numberOfChannels; i++) {
    let energy = 0;
    const x = audio.getChannelData(i);
    for (let j = 0; j < x.length; j++) energy += x[j] * x[j];
    if (energy > best) { best = energy; channel = i; }
  }
  return { vowel, pcm: audio.getChannelData(channel).slice(), rate: audio.sampleRate };
}

export async function fitFiles(module: WebAssembly.Module, createWorker: () => Worker, basis: VoiceBasis,
  files: Partial<Record<Vowel, File>>, signal: AbortSignal, progress: (f: number) => void, fitTissue = false, retry?: FitRetry,
  fitPlacement = false): Promise<VoiceFit> {
  signal.throwIfAborted();
  checkFitOptions(fitTissue, fitPlacement);
  const context = new OfflineAudioContext(1, 1, 48000);
  const clips: VowelClip[] = [];
  for (const vowel of ["a", "i", "u", "e", "o"] as const) {
    const file = files[vowel];
    if (!file) continue;
    clips.push(await decode(context, vowel, file, signal));
    signal.throwIfAborted();
  }
  checkFitClips(clips, basis.kana);
  const worker = createWorker();
  let cancel: () => void;
  try {
    return await new Promise<VoiceFit>((resolve, reject) => {
      cancel = () => reject(signal.reason);
      signal.addEventListener("abort", cancel, { once: true });
      worker.onerror = worker.onmessageerror = () => reject(new Error("Could not start the fitting worker."));
      worker.onmessage = ({ data }: MessageEvent<FitMessage>) => {
        if (signal.aborted) return;
        if ("progress" in data) progress(data.progress);
        else if ("result" in data) {
          if (retry) {
            retry.module = module;
            retry.plain = data.plain;
          }
          resolve(data.result);
        }
        else if (data.vowel) reject(new Error(`${data.vowel.toUpperCase()}: sing a steady vowel at 80–600 Hz without accompaniment.`));
        else reject(new Error(basis.tissue === 1
          ? "Could not sustain the simulated vowels. Try more breath pressure or a different voice type."
          : "Could not sing these vowels. Try a different voice type."));
      };
      // Structured cloning into a fresh worker changes the module's identity.
      // Check it here, before sending the previous result across.
      const plain = retry?.module === module ? retry.plain : undefined;
      worker.postMessage({ module, basis, clips, fitTissue, fitPlacement, plain } satisfies FitRequest, clips.map((c) => c.pcm.buffer));
    });
  } finally {
    signal.removeEventListener("abort", cancel!);
    worker.onmessage = null;
    worker.terminate();
  }
}
