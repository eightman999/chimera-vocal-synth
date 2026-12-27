/** The same planner, source patch and human airway as Sing, offline. Each
 * trial starts a fresh singer at a fixed pitch, with no vibrato or effects. */
import { jsonCall, type ChimeraExports } from "../wasm/jsonCall.ts";
import type { Plan, Syllable } from "../wasm/types.ts";
import { GESTURE_RECORD, LAYOUT_VERSION, scheduleRecords, setArtic, setBody, setSource, type EngineExports } from "../wasm/wire.ts";
import { kanaVowels, type VoiceBasis, type VoiceDials, type Vowel } from "./voiceFit.ts";

export const PROBE_RATE = 48000;

export function vowelProbe(module: WebAssembly.Module, basis: VoiceBasis) {
  const x = new WebAssembly.Instance(module, {}).exports as unknown as EngineExports & ChimeraExports;
  if (x.chimera_layout_version() !== LAYOUT_VERSION || x.chimera_gesture_record_size() !== GESTURE_RECORD) {
    throw new Error("Incompatible voice engine");
  }
  const { style, natural, openness, support, posture, register, pitchAdapt, nasal, lungs, raw, strain, chest, onset } = basis;
  // Japanese sung vowels have their own targets. Derive them from the
  // same spelling rules as the song, once per search, before the trials.
  const syllables = new Map<Vowel, Syllable>();
  if (basis.kana) {
    for (const key of Object.keys(kanaVowels) as Vowel[]) {
      const [syl] = jsonCall<Syllable[]>(x, "lyricsToSyllables", { text: kanaVowels[key], lang: "en" });
      if (!syl) throw new Error("Missing kana vowel");
      syllables.set(key, syl);
    }
  }
  return (dials: VoiceDials, vowel: Vowel, hz: number) => {
    const body = { ...basis.body, ...dials.body };
    const midi = 69 + 12 * Math.log2(hz / 440);
    const syl = syllables.get(vowel) ?? { text: vowel, onset: [], nucleus: { ipa: vowel }, coda: [], wordEnd: true };
    const plan = jsonCall<Plan>(x, "planSong", {
      notes: [{ midi, beats: 1.5, syl }],
      options: { body, bpm: 60, t0: 0.06, vibrato: 0, style, natural, openness, support, posture, register, pitchAdapt, nasal, lungs },
    });
    const h = x.engine_new(PROBE_RATE);
    try {
      setBody(x, h, body);
      if (basis.artic) setArtic(x, h, basis.artic, basis.tipFree);
      setSource(x, h, {
        // Fry pulls the fundamental towards 48 Hz. As with vibrato, leave it
        // out of the fixed-frequency measurement and on the live voice.
        ...basis.source, ...dials.source, f0: hz, voiced: true, vibratoDepth: 0, fry: 0,
        natural, lungs, lungSupport: support, raw, strain, chest, onset,
      });
      scheduleRecords(x, h, plan.gestures, 0, false);
      // Skip the attack and read 200 ms before the final release. The C ABI
      // accepts at most 4096 samples per call. Copy out before rendering again.
      for (let i = 0; i < 3; i++) x.engine_render(h, 4000);
      const pcm = new Float32Array(9600);
      for (let i = 0; i < pcm.length; i += 3200) {
        const p = x.engine_render(h, 3200);
        pcm.set(new Float32Array(x.memory.buffer, p, 3200), i);
      }
      return pcm;
    } finally {
      x.engine_free(h);
    }
  };
}
