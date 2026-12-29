import { jsonCall, type ChimeraExports } from "../wasm/jsonCall.ts";
import type { Plan, Syllable } from "../wasm/types.ts";
import { GESTURE_RECORD, LAYOUT_VERSION, scheduleRecords, setArtic, setBody, setSource, type EngineExports } from "../wasm/wire.ts";
import { measureVowel, vowelMeter } from "./vowelMeasure.ts";
import { kanaVowels, type VoiceBasis, type VoiceDials, type Vowel } from "./voiceFit.ts";

export const PROBE_RATE = 48000;
const WINDOW = 9600; // 200 ms
const EXTENDED = 24000; // 500 ms

/** Independent snapshots, including when a caller holds on to several trials. */
export function vowelProbe(module: WebAssembly.Module, basis: VoiceBasis) {
  return makeProbe(module, basis);
}

/** For Fit's synchronous scoring only. The next trial can overwrite this view. */
export function fitProbe(module: WebAssembly.Module, basis: VoiceBasis) {
  const mode = basis.tissue === 1 ? "fit" : false;
  const render = makeProbe(module, basis, new Float32Array(mode ? EXTENDED : WINDOW));
  return (dials: VoiceDials, vowel: Vowel, hz: number) => render(dials, vowel, hz, mode);
}

/** The same planner, source patch and human airway as Sing, offline. Each
 * trial starts a fresh singer at a fixed pitch, with no vibrato or effects. */
function makeProbe(module: WebAssembly.Module, basis: VoiceBasis, scratch?: Float32Array) {
  let meter: ReturnType<typeof vowelMeter> | undefined;
  const x = new WebAssembly.Instance(module, {}).exports as unknown as EngineExports & ChimeraExports;
  if (x.chimera_layout_version() !== LAYOUT_VERSION || x.chimera_gesture_record_size() !== GESTURE_RECORD) {
    throw new Error("Incompatible voice engine");
  }
  const { style, natural, openness, support, posture, register, pitchAdapt, nasal, lungs, raw, strain, chest, onset, tissue } = basis;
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
  function render(dials: VoiceDials, vowel: Vowel, hz: number): Float32Array;
  function render(dials: VoiceDials, vowel: Vowel, hz: number, checkTissue: boolean | "fit"): Float32Array | null;
  function render(dials: VoiceDials, vowel: Vowel, hz: number, checkTissue: boolean | "fit" = false): Float32Array | null {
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
        natural, lungs, lungSupport: support, raw, strain, chest, onset, tissue,
      });
      scheduleRecords(x, h, plan.gestures, 0, false);
      // Skip the attack and read 200 ms before the final release. The C ABI
      // accepts at most 4096 samples per call. Copy out before rendering again.
      for (let i = 0; i < 3; i++) x.engine_render(h, 4000);
      if (!checkTissue) {
        const pcm = scratch ?? new Float32Array(WINDOW);
        for (let i = 0; i < pcm.length; i += 3200) {
          const p = x.engine_render(h, 3200);
          pcm.set(new Float32Array(x.memory.buffer, p, 3200), i);
        }
        return pcm;
      }

      // Test for measured inferior-edge crossings in each 20 ms. Breath
      // noise can carry a convincing spectrum even if neither fold moves.
      const block = 960, expected = hz * block / PROBE_RATE;
      let cycles = x.engine_tissue_cycles(h);
      // Keep an explicit validity mask, too: the pitch detector low-passes
      // its input and a little energy can ring across a silent boundary.
      let invalid = 0;
      const collect = (pcm: Float32Array, length: number) => {
        invalid = 0;
        for (let i = 0; i < length; i += block) {
          const p = x.engine_render(h, block);
          pcm.set(new Float32Array(x.memory.buffer, p, block), i);
          const next = x.engine_tissue_cycles(h);
          const observed = (next - cycles) >>> 0;
          cycles = next;
          let energy = 0;
          for (let j = i; j < i + block; j++) energy += pcm[j] * pcm[j];
          // Allow one partial cycle at the boundaries and some pitch motion.
          if (!observed || Math.abs(observed - expected) > 1 + expected * 0.12 ||
            !Number.isFinite(energy) || energy < block * 1e-8) {
            invalid |= 1 << (i / block);
            // A silent hop disqualifies every analysis window touching it.
            pcm.fill(0, i, i + block);
          }
        }
        return invalid === 0;
      };
      if (checkTissue === true) {
        const pcm = new Float32Array(WINDOW);
        return collect(pcm, pcm.length) ? pcm : null;
      }

      // Never select a window by its fit score. Keep the first 200 ms if
      // steady. Only a late or irregular onset gets another 500 ms of the
      // same sustained trial. The original reference and pitch stay fixed.
      const pcm = scratch ?? new Float32Array(EXTENDED);
      const steady = () => {
        try {
          const m = scratch
            ? (meter ??= vowelMeter(EXTENDED, PROBE_RATE))(pcm)
            : measureVowel(pcm, PROBE_RATE);
          for (let i = m.start; i < m.end; i += block) {
            if (invalid & (1 << (i / block))) return null;
          }
          return Math.abs(m.hz / hz - 1) <= 0.06 ? pcm.subarray(m.start, m.end) : null;
        } catch {
          return null;
        }
      };
      if (collect(pcm, WINDOW)) {
        // The first window was always measured with a silent tail. A
        // previous trial may have needed the full half second.
        if (scratch) pcm.fill(0, WINDOW);
        const first = steady();
        if (first) return first;
      }
      collect(pcm, pcm.length);
      return steady();
    } finally {
      x.engine_free(h);
    }
  }
  return render;
}
