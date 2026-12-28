/** Engine types as the UI sees them (the JSON shapes of the Rust engine's serde types). */
export type ArticKey = "jaw" | "tbX" | "tbY" | "ttX" | "ttY" | "ttCurl" | "root" | "lipAp" | "lipProt" | "lipWidth" | "labiodental" | "velum" | "larynx" | "epilarynx" | "ventricular" | "lateral" | "dorsum";
export type SourceKey = "abduction" | "closure" | "breath" | "f0" | "vibrato" | "register" | "vibratoRate";
export type ControlKey = ArticKey | SourceKey;

export interface Gesture {
  t0: number;
  t1: number;
  rampIn: number;
  rampOut: number;
  strength: number;
  targets: Partial<Record<ControlKey, number>>;
  /** articulator speed multiplier while active and during `releaseHold` seconds after t1 */
  speed?: number;
  releaseHold?: number;
  /** label for visualisation (phoneme / gesture name) */
  label?: string;
  /** open-ended gestures (a sung note held until its key is released) end via release(tag) */
  tag?: number;
  /** The singer's multiplier on live depth edits, including zero at a straight attack. */
  vibratoScale?: number;
  /** Live Ring retained in a style's epilarynx target. Absent on absolute gestures. */
  ringBase?: number;
}

export interface Vec {
  x: number;
  y: number;
}

export interface HumanArtic {
  jaw: number;
  /** tongue body centre, in the jaw's frame (the jaw carries it): see `tongueBodyInHead` / `tongueBodyInJaw` */
  tbX: number;
  tbY: number;
  ttX: number;
  ttY: number;
  ttCurl: number;
  root: number;
  lipAp: number;
  lipProt: number;
  lipWidth: number;
  labiodental: number;
  velum: number;
  larynx: number;
  epilarynx: number;
  ventricular: number;
  lateral: number;
  dorsum: number;
}

/**
 * A body between the three calibrated ones (mirrors the engine's BodyMix): `female` from the adult
 * male (0) to the adult female (1), `child` from adult (0) to child (1). The rest is one person's
 * build on top of that average (the engine's BodyTraits; lengths default to 1, others to 0).
 */
export interface BodyMix {
  female: number;
  child: number;
  /** the whole head and neck, 0.8..1.2 */
  size?: number;
  /** the pharynx's length on its own, 0.8..1.25 */
  throat?: number;
  /** the vocal folds' length, 0.6..1.5 (longer speaks lower) */
  folds?: number;
  /** Thickness of the vibrating edge, relative to the body, 0.7..1.3 */
  thickness?: number;
  /** Length of the tube just above the folds, 0.85..1.15 */
  tube?: number;
  /** Depth of the piriform fossae, 0.8..1.2 */
  fossa?: number;
  /** Independent, repeatable performance, 0..99 */
  take?: number;
  /** the extra paranasal sinuses, 0..1 */
  sinuses?: number;
  /** the lowest and highest notes (MIDI) this person sings with ease (0 or left out: what the build gives, `rangeOf` in src/ui/body.ts) */
  low?: number;
  high?: number;
}

/** A person to start from: a build, a way of using the folds and a singing style. */
export interface VoiceType {
  id: string;
  name: string;
  body: BodyMix;
  style: string;
  /** vibrato depth (cents) */
  vibrato: number;
  /** what it changes in the default source */
  source: Partial<VoiceSource>;
}

export interface HumanBody {
  name: string;
  /** overall size scale (1 = adult male) */
  scale: number;
  /** extra pharynx length scale (female/child have proportionally shorter pharynx) */
  pharynx: number;
  /** tongue body radius (cm, before scale) */
  tongueRadius: number;
  /** max lip width (cm, before scale) */
  lipWidth: number;
  /** length of the membranous vocal fold, the part that vibrates (1 = adult male) */
  foldLength: number;
  thickness: number;
  tube: number;
  fossa: number;
  take: number;
  /** how much more of the cycle the folds spend apart than an adult man's (0.13 = 13 points of open quotient) */
  openPhase: number;
  /** how far the extra paranasal sinuses open into the nose, 0..1 */
  sinuses: number;
  /** the lowest and highest notes (MIDI) sung with ease */
  range: [number, number];
}

export interface ArticSpec {
  min: number;
  max: number;
  /** natural frequency (Hz) of the critically damped tracking dynamics */
  hz: number;
}

export interface GridSample {
  inner: Vec;
  outer: Vec;
  mid: Vec;
  d: number;
  area: number;
  s: number;
  region: 0 | 1 | 2 | 3;
  ray: number;
}

export interface HumanFrame {
  outer: Vec[];
  inner: Vec[];
  tongue: Vec[];
  velum: Vec[];
  upperLip: Vec[];
  lowerLip: Vec[];
  upperTeeth: Vec[];
  lowerTeeth: Vec[];
  jawBone: Vec[];
  epiglottis: Vec[];
  nasalCavity: Vec[];
  glottis: Vec;
  grid: GridSample[];
  length: number;
  pharynxLength: number;
  teethS: number;
  lipS: number;
  velumPort: number;
  lipArea: number;
  tongueCenter: Vec;
  tongueRadius: number;
  tip: Vec;
  splitIndex: number;
}

export interface VoiceSource {
  f0: number;
  glide: number;
  pressure: number;
  breathiness: number;
  tension: number;
  fry: number;
  roughness: number;
  vibratoDepth: number;
  vibratoRate: number;
  drift: number;
  voiced: boolean;
  /** 0 dark … 1 bright (default 0.25: as tension sets it) */
  brightness: number;
  /** 0..1 how much air the lungs hold: 0 (default) a bottomless breath, 1 a real vital capacity that phrases spend and pauses refill */
  lungs: number;
  /** 0..1 how well the breath holds its pressure against the lungs' recoil (hosts pass Sing's support); only with lungs > 0 */
  lungSupport: number;
  /** 0..1 the body's part in the vibrato (default 0: none): the lung pressure and the folds' tension swing with it, and its extent and rate wander. Scaled by the vibrato's depth, so no vibrato is no change */
  vibratoPulse: number;
  /** 0..1 contribution of pressure-coupled folds and the voiced jet in Sing */
  natural: number;
  /** 0..1 slack cheeks: they swing with the voice, damp the first formant and are heard through the skin */
  cheeks: number;
  /** 0..1 the least head register the voice sings in, whatever the note: 1 is a falsetto */
  falsetto: number;
  /** 0..1 the false folds swing at a half or a third of the voice's rate: a growl, enka's unari */
  growl: number;
  /** 0..1 how much the voice shows a note outside its range (BodyMix low and high): pressed and pushed above it, slack and weak below */
  strain: number;
  /** 0..1 the unsteadiness of a living voice: rough starts and ends, patches of hoarseness, more of it short of air */
  raw: number;
  /** 0..1 how loud the breath between phrases is drawn; only with lungs > 0 */
  inhale: number;
  /** -1..1 air before contact to firm attack */
  onset: number;
  /** 0..1 carry chest voice into loud high notes */
  chest: number;
  /** 1 for pressure-driven tissue oscillation, 0 for the original pulse source */
  tissue: number;
  /** Multipliers for the pressure-driven folds only. All four are neutral at 1. */
  upperMass: number;
  foldCoupling: number;
  foldDamping: number;
  restGap: number;
  /** Tissue only. Opposite tension offsets 0..0.12, with reciprocal mass factors. */
  foldAsymmetry: number;
  /** Abdominal share of static respiratory compliance, 0.14..0.55 (default 0.35). */
  abdomen: number;
  /** Larynx height offset in template cm, −0.8..0.8 (default 0, positive raises it). */
  larynxHeight: number;
  /** Relative width of the lower pharynx, 0.75..1.30 (default 1). */
  pharynxWidth: number;
}

export interface VoiceTelemetry {
  artic: Float32Array;
  phAreas: Float32Array;
  orAreas: Float32Array;
  phLen: number;
  orLen: number;
  pressureRms: Float32Array;
  flow: Float32Array;
  velumPort: number;
  glottalArea: Float32Array;
  glottalFlow: Float32Array;
  f0: number;
  voicing: number;
  pLung: number;
  outRms: number;
  noiseLevel: number;
  noiseNode: number;
  gate: number;
  /** voice clock (s) for score playheads */
  clock: number;
  /** air in the lungs, 0 (residual volume) … 1 (vital capacity); 1 while the source's lungs are 0 */
  lungVolume: number;
  /** labels of gestures active now (most recent first) */
  active: string[];
}

export interface Segment {
  ipa: string;
  dur?: number;
  stress?: number;
  f0?: number;
  wordEnd?: boolean;
  /** start of an internal component of a hyphenated English speech word */
  componentStart?: boolean;
  /** a voiceless stop or affricate's aspiration as its front end decides it */
  aspirated?: boolean;
  /** how long an aspirated stop aspirates (s); unset: 50 ms */
  vot?: number;
  /** tighten the glottal closing ramp on an aspirated stop with a short `vot` (Finnish unaspirated /p t̪ k/) */
  shortRamp?: boolean;
  /** fraction of the usual glottal opening for a voiceless oral consonant */
  abductionScale?: number;
  /** a vowel said with the velum lowered (IPA combining tilde) */
  nasalized?: boolean;
  /** a consonant with a secondary palatal gesture, the tongue body raised and fronted (IPA ʲ) */
  palatalized?: boolean;
  /** breathy voice: a voiced stop or affricate's release (IPA ʱ), or a vowel (combining diaeresis below) */
  breathy?: boolean;
  /** a vowel said with no voice, the folds apart through it (Japanese す in です) */
  devoiced?: boolean;
  /** speech: this sound's own pitch, in semitones from the speaker's (Japanese's high and low morae) */
  tone?: number;
  /** Spanish /l/ releases laterally into a following stop; false for other front ends */
  lateralRelease?: boolean;
  /** a vowel that is a glide off the vowel before it, reached over this long (s): one movement, not a second held vowel */
  glide?: number;
  /** a long sound: this many times the duration rules' length (Turkish's vowel before ğ) */
  length?: number;
}

/** What the engine will not say as written in a piece of IPA text (see `skippedIpa`). */
export interface SkippedIpa {
  /** symbols it does not know (a tone letter, a click, a capital, a typo) */
  unknown: string[];
  /** symbols it knows but has no sound for (a vowel letter without a calibrated vowel) */
  noSound: string[];
  /** letters written with a mark it does not model or cannot apply there: the letter is said, the mark is not */
  ignoredMarks: string[];
}

export interface PlannedSegment {
  ipa: string;
  t0: number;
  t1: number;
  stress?: number;
  kind: string;
}

export interface Plan {
  gestures: Gesture[];
  segments: PlannedSegment[];
  end: number;
}

/** The language Latin-script words are read in: their script can't tell English, Turkish, Spanish
 *  and Finnish apart, so the player chooses (Rust's `syllables::Lang`). Hangul and Cyrillic go to
 *  their own front ends. */
export type Lang = "en" | "tr" | "es" | "fi";

export interface Phrase {
  segments: Segment[];
  intonation: "statement" | "question";
  /** pause after the phrase (s) */
  pause: number;
  words: string[];
}

export interface Syllable {
  text: string;
  onset: Segment[];
  nucleus: Segment;
  coda: Segment[];
  melisma?: boolean;
  /** On a live key, hold this consonant in place of the continuing vowel. */
  liveHold?: string;
  /** The previous key held the long part of this onset. */
  heldOnset?: boolean;
  wordEnd: boolean;
  phraseEnd: boolean;
  /** pitch bends inside the sung note, written by the syllable's front end (a tone, an accent) */
  pitch?: Bend[];
  /** nasalise this fraction of the vowel before a closing rhyme's nasal coda (see `closing`; unset: none) */
  nasalLead?: number;
  /** the rhyme's ending (an off-glide, a nasal coda) is one closing movement at the note's end, this long at most (s); unset: a held part */
  closing?: number;
  /** how long after the onset's last consonant the voice starts (s); a song starts the vowel that long before its beat. Unset: the vowel's segment starts on the beat */
  voiceLag?: number;
  /** Alternative single consonant when sung through from a preceding vowel. */
  linkedOnset?: Segment;
  /** in a song the consonants before this syllable's vowel take at most this share of the time since the vowel before, shortening in proportion. Unset: they keep their lengths */
  onsetShare?: number;
  /** share of a sung falling/opening diphthong's held vowel spent on the off-glide (unset: 0.2) */
  offglideShare?: number;
}

/** A bend of the pitch inside a sung note: `st` semitones, at its vowel's start or end, over `len` of the vowel (at most `max` s). */
export interface Bend {
  at: "start" | "middle" | "end";
  len: number;
  max: number;
  st: number;
}

export interface SungNote {
  midi: number;
  /** length in beats */
  beats: number;
  syl: Syllable;
}

export type BeatRole = "kick" | "snare" | "hat" | "perc" | "bass";
export type Airstream = "pulmonic" | "ejective" | "click" | "ingressive" | "voiced";

export interface BeatStep {
  id: string;
  note?: number;
  accent?: number;
}

/** A beatbox sound as the UI lists it (its gestures are built in the engine). */
export interface BeatSound {
  id: string;
  name: string;
  role: BeatRole;
  airstream: Airstream;
  hint: string;
  latency: number;
}

export interface BeatPreset {
  name: string;
  bpm: number;
  swing: number;
  text: string;
}

export interface DemoSong {
  name: string;
  bpm: number;
  lyrics: string;
  notes: [number, number][];
  octave: { male: number; female: number; child: number };
}

export interface VowelRef {
  ipa: string;
  /** example word / description */
  example: string;
  male: [number, number, number];
  female: [number, number, number];
  child: [number, number, number];
  round: boolean;
  /** 0 close … 1 open */
  height: number;
  /** 0 front … 1 back */
  back: number;
}

export type CreatureGroup = "human" | "bird" | "mammal" | "marine" | "reptile" | "amphibian" | "insect" | "crustacean" | "fantasy";

export interface ParamDef {
  key: string;
  label: string;
  min: number;
  max: number;
  default: number;
  unit?: string;
  log?: boolean;
  /** smoothing time constant (s) */
  smooth?: number;
  /** "pitch" params follow the keyboard */
  role?: "pitch";
  /** decimals for display */
  digits?: number;
}

export interface CallKey {
  t: number;
  v: Record<string, number>;
  curve?: "lin" | "exp" | "step";
}

export interface CallDef {
  id: string;
  name: string;
  hint: string;
  keys: CallKey[];
  pitchRef?: number;
}

/** A creature: the engine's definition joined with its drawing data (src/ui/creatureVisuals.ts). */
export interface CreatureDef {
  id: string;
  name: string;
  latin: string;
  group: CreatureGroup;
  blurb: string;
  role: string;
  oversample: number;
  gateTimes?: { attack: number; release: number };
  params: ParamDef[];
  calls: CallDef[];
  visual: import("../ui/creatureVisuals.ts").CreatureVisual;
}

export interface CreatureTelemetry {
  kind: "creature";
  id: string;
  params: Record<string, number>;
  gate: number;
  outRms: number;
  clock: number;
  /** per tube: areas (cm²) and acoustic pressure RMS (dyn/cm², static pressure removed) per node */
  tubes: Record<string, { areas: Float32Array | number[]; rms: Float32Array | number[] }>;
  source: Record<string, number>;
  call: string | null;
}
