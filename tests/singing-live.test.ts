/**
 * Sing mode's live path end to end, without a browser: the key handling in src/ui/singing.ts
 * talks to a stand-in for the audio engine that does what the worklet does with each message
 * (schedule at clock + lead, release by tag, cancel), on the real engine (the wasm build, in its
 * own instance as in the worklet). The store's tab switches are tested here too, against the
 * same stand-in: a second file mocking the engine module would replace this one's mid-run.
 */
import { describe, expect, mock, test } from "bun:test";
import { readFileSync } from "node:fs";
import { gunzipSync } from "node:zlib";
import { initEngine, WasmVoice } from "./harness.ts";
import type { Gesture } from "../src/wasm/types.ts";
const MALE = { female: 0, child: 0 };

await initEngine();
const { activation } = await import("../src/wasm/engine.ts");
const { AudioEngine } = await import("../src/audio/AudioEngine.ts");
const midiToHz = (m: number) => 440 * Math.pow(2, (m - 69) / 12);

const FS = 48000;
let voice = new WasmVoice(FS);
/** what the worklet answers when a scheduled plan starts (singing.ts registers one at import) */
let planned: (m: { type: "planned"; id: number; t0: number; end: number }) => void = () => {};
/** what the store does when the audio is rebuilt lighter (an overloaded device) */
let rebuilt: () => void = () => {};
const fakeEngine = {
  latest: null,
  voiceClock: () => voice.clock,
  onPlanned: (f: typeof planned) => ((planned = f), () => {}),
  onRebuilt: (f: () => void) => ((rebuilt = f), () => {}),
  scheduleGestures: (gs: Gesture[], lead = 0.006) => {
    voice.schedule(gs, lead);
  },
  schedule: (plan: { gestures: Gesture[] }) => {
    voice.schedule(plan.gestures, 0.03, true);
    return 1;
  },
  release: (tag: number) => voice.release(tag),
  stopSpeech: () => voice.stop(),
};
let startAudio: () => void = () => {};
const engineStub = new Proxy(
  {
    ...fakeEngine,
    start: () => new Promise<void>((r) => (startAudio = r)),
  } as Record<string, unknown>,
  // every other engine call the store makes (volume, body, gate…) does nothing here
  { get: (t, k) => (k in t ? t[k as string] : () => {}), set: (t, k, v) => ((t[k as string] = v), true) },
);
mock.module("../src/audio/AudioEngine.ts", () => ({ engine: engineStub }));
const { useSing, singNoteOn, singNoteOff, playTune, stopSinging, tickSinging } = await import("../src/ui/singing.ts");
const gesturesOf = () => voice.score();
/** breath the score is giving now (strength-weighted activation of breath gestures) */
const breathNow = () => {
  const t = voice.clock;
  let breath = 0;
  for (const g of voice.score()) if (g.targets.breath !== undefined) breath += activation(g, t) * g.strength;
  return breath;
};

/** Render `sec` seconds; per 2.7 ms block: f0, voicing, output RMS, narrowest oral area. */
function run(sec: number) {
  const n = Math.round(sec * FS);
  const f0: number[] = [], voicing: number[] = [], rms: number[] = [], minOral: number[] = [];
  for (let i = 0; i < n; i += 128) {
    const m = Math.min(128, n - i);
    const out = voice.render(m);
    let e = 0;
    for (let j = 0; j < m; j++) e += out[j] * out[j];
    rms.push(Math.sqrt(e / m));
    const st = voice.state();
    f0.push(st.f0);
    voicing.push(st.voicing);
    let mn = Infinity;
    for (const a of st.orAreas) mn = Math.min(mn, a);
    minOral.push(mn);
  }
  // the last 40 % of the span, where a note has settled
  const late = <T,>(xs: T[]) => xs.slice(Math.floor(xs.length * 0.6));
  return { f0, voicing, rms, minOral, late };
}
const median = (xs: number[]) => [...xs].sort((a, b) => a - b)[Math.floor(xs.length / 2)];
const cents = (f: number, midi: number) => 1200 * Math.log2(f / midiToHz(midi));

describe("Sing mode, live keys", () => {
  test("a short っ key closes for the next consonant and leaves time for its vowel", () => {
    const before = useSing.getState();
    try {
      for (const [text, tissue] of [["あっか", 0], ["あっきゃ", 1]] as const) {
        voice = new WasmVoice(FS);
        voice.setSource({ natural: 1, tissue, voiced: true, pressure: 9 });
        useSing.getState().setVibrato(0);
        useSing.getState().setLyrics(text);
        singNoteOn(55, 96, MALE);
        run(0.192);
        singNoteOn(57, 96, MALE);
        singNoteOff(55, MALE);
        const hold = run(0.192);
        singNoteOn(59, 96, MALE);
        singNoteOff(57, MALE);
        const vowel = run(0.192);
        singNoteOff(59, MALE);
        expect(Math.max(...hold.late(hold.minOral))).toBeLessThan(0.05);
        expect(vowel.rms.some((level, i) => level > 0.01 && vowel.minOral[i] > 0.15 && vowel.voicing[i] > 0.5)).toBe(true);
        stopSinging();
      }
    } finally {
      stopSinging();
      useSing.setState(before);
    }
  });

  test("a held Japanese nasal follows its key, including a legato coda", () => {
    const before = useSing.getState();
    try {
      for (const [text, first] of [["ん", false], ["あんぱ", true], ["あんた", true], ["あん", true]] as const) {
        voice = new WasmVoice(FS);
        useSing.getState().setVibrato(0);
        useSing.getState().setLyrics(text);
        if (first) {
          singNoteOn(48, 96, MALE);
          run(0.35);
        }
        singNoteOn(57, 96, MALE);
        const hum = run(0.55);
        expect(Math.abs(cents(median(hum.late(hum.f0)), 57))).toBeLessThan(30);
        if (first) singNoteOff(48, MALE);
        singNoteOff(57, MALE);
        stopSinging();
      }
    } finally {
      stopSinging();
      useSing.setState(before);
    }
  });

  test("a vowel held across keys approaches the break in the direction of the glide", () => {
    const before = useSing.getState();
    const glide = (first: number) => {
      voice = new WasmVoice(FS);
      useSing.getState().setLyrics("あ -");
      singNoteOn(first, 90, MALE);
      run(0.12);
      singNoteOn(62, 90, MALE);
      const value = voice.score().flatMap((g) => g.targets.register ?? []).at(-1);
      singNoteOff(first, MALE);
      singNoteOff(62, MALE);
      stopSinging();
      return value;
    };
    try {
      before.setStyle("solo");
      before.setRegister(1);
      expect(glide(57)).toBeLessThan(0.4);
      expect(glide(69)).toBeGreaterThan(0.6);
    } finally {
      stopSinging();
      useSing.setState(before);
    }
  });

  test("a partial posture carries live Ring past the label without disturbing vibrato or the next record", async () => {
    const { lyricsToSyllables, planSong, planNoteOn } = await import("../src/wasm/engine.ts");
    const [syl] = lyricsToSyllables("あ");
    const options = { body: MALE, style: "solo", posture: 0.01, vibrato: 35 };
    const v = new WasmVoice(FS);
    for (const gs of [
      planSong([{ syl, midi: 57, beats: 2 }], { ...options, bpm: 60, t0: 0.2 }).gestures,
      planNoteOn(syl, 57, { ...options, tag: 2 }),
    ]) {
      const vowel = gs.find((g) => g.targets.epilarynx !== undefined)!;
      expect(vowel.ringBase).toBeCloseTo(0.99, 6);
      const label = "あいうえおかきく"; // all 24 bytes
      v.schedule([{ ...vowel, label, vibratoScale: 0.625 }], 0, true);
      expect(v.score()[0]).toMatchObject({ label, vibratoScale: 0.625, ringBase: vowel.ringBase });
      // The record area is reused for an older absolute gesture.
      v.schedule([{ ...vowel, ringBase: undefined }], 0, true);
      expect(v.score()[0].ringBase).toBeUndefined();
    }
  });

  test("changing depth from zero keeps the singer's vibrato shape on held notes and tunes", async () => {
    const { lyricsToSyllables, planSong, planNoteOn, planMelisma } = await import("../src/wasm/engine.ts");
    const [syl] = lyricsToSyllables("あ");
    const v = new WasmVoice(FS);
    const depths = (gs: Gesture[]) => gs.flatMap((g) => g.targets.vibrato ?? []);
    const options = (vibrato: number) => ({ body: MALE, vibrato, style: "opera", vibratoShape: 1 });
    for (const plan of [
      (depth: number) => planSong([{ syl, midi: 57, beats: 4 }], { ...options(depth), bpm: 80, t0: 0.1 }).gestures,
      (depth: number) => planNoteOn(syl, 57, { ...options(depth), tag: 1 }),
      (depth: number) => planMelisma(60, { ...options(depth), tag: 1 }),
    ]) {
      v.schedule(plan(0), 0.03, true);
      for (const cents of [48, 0, 32]) {
        v.setSungVibrato(cents);
        const expected = depths(plan(cents));
        const got = depths(v.score());
        expect(expected.length).toBeGreaterThan(0);
        expect(got.length).toBe(expected.length);
        expected.forEach((d, i) => expect(got[i]).toBeCloseTo(d, 10));
      }
    }
  });

  test("each key sings the next syllable at its pitch; legato, melisma and release to silence", () => {
    voice = new WasmVoice(FS);
    useSing.getState().setVibrato(0);
    useSing.getState().setLyrics("la ma -");
    expect(useSing.getState().syllables.map((s) => s.text)).toEqual(["la", "ma", "~"]);
    run(0.1);

    // first key: /la/ on A2
    singNoteOn(45, 96, MALE);
    expect(useSing.getState().cursor).toBe(1);
    const a = run(0.5);
    expect(Math.abs(cents(median(a.late(a.f0)), 45))).toBeLessThan(30);
    expect(Math.min(...a.late(a.voicing))).toBeGreaterThan(0.5);

    // second key pressed while the first is down: legato into /ma/ on C3 (the lips close once)
    singNoteOn(48, 96, MALE);
    const b = run(0.5);
    expect(Math.abs(cents(median(b.late(b.f0)), 48))).toBeLessThan(30);
    expect(Math.min(...b.minOral)).toBeLessThan(0.05); // the /m/ closure
    expect(Math.min(...b.late(b.minOral))).toBeGreaterThan(0.2); // open again on the vowel

    // releasing the first key (no longer sounding) changes nothing
    singNoteOff(45, MALE);
    const c = run(0.2);
    expect(Math.min(...c.voicing)).toBeGreaterThan(0.5);

    // melisma: the vowel carries on to E3 without a consonant
    singNoteOn(52, 96, MALE);
    expect(useSing.getState().cursor).toBe(0); // wrapped round
    const d = run(0.5);
    expect(Math.abs(cents(median(d.late(d.f0)), 52))).toBeLessThan(30);
    expect(Math.min(...d.minOral)).toBeGreaterThan(0.2);
    expect(Math.min(...d.voicing)).toBeGreaterThan(0.5);

    // releasing E3 while C3 is still down glides back to C3 on the same vowel
    singNoteOff(52, MALE);
    const e = run(0.4);
    expect(Math.abs(cents(median(e.late(e.f0)), 48))).toBeLessThan(30);
    expect(Math.min(...e.voicing)).toBeGreaterThan(0.5);

    // last key up: the note ends and the voice falls silent
    singNoteOff(48, MALE);
    const f = run(0.6);
    let peak = 0;
    for (const r of [...a.rms, ...b.rms]) peak = Math.max(peak, r);
    expect(Math.max(...f.rms.slice(Math.floor(0.3 * FS / 128)))).toBeLessThan(peak * 0.003); // < -50 dB
  });

  test("a soft key breathes less than a hard one", () => {
    const level = (velocity: number) => {
      voice = new WasmVoice(FS);
      useSing.getState().setLyrics("ah");
      run(0.05);
      singNoteOn(50, velocity, MALE);
      const r = run(0.5);
      singNoteOff(50, MALE);
      run(0.4);
      return { rms: median(r.late(r.rms)) };
    };
    const soft = level(30), hard = level(127);
    if (process.env.SING_VERBOSE) console.log(`hard vs soft key: ${(20 * Math.log10(hard.rms / soft.rms)).toFixed(1)} dB`);
    expect(hard.rms / soft.rms).toBeGreaterThan(1.6); // > 4 dB
  });

  test("a tune still waiting for audio or the dictionary is cancelled by a stop", async () => {
    voice = new WasmVoice(FS);
    let scheduled = 0;
    const schedule = engineStub.schedule as typeof fakeEngine.schedule;
    engineStub.schedule = (plan: { gestures: Gesture[] }) => (scheduled++, schedule(plan));
    let go!: () => void;
    const waiting = playTune("dreamy", MALE, () => new Promise<void>((r) => (go = r)));
    stopSinging(); // e.g. the mode changed while audio was starting
    go();
    expect(await waiting).toBe(false);
    expect(scheduled).toBe(0);
    expect(useSing.getState().playing).toBeNull();
    expect(await playTune("dreamy", MALE, () => Promise.resolve())).toBe(true);
    expect(scheduled).toBe(1);
    expect(useSing.getState().playing).toBe("dreamy");
    stopSinging();
    engineStub.schedule = schedule;
  });

  test("a tune sings the player's own words and leaves them as they are; the end is reported once", async () => {
    voice = new WasmVoice(FS);
    const sing = useSing.getState;
    sing().setLyrics("my own words to sing");
    sing().setCursor(2);
    let ended = 0;
    await playTune("joyful", MALE, () => Promise.resolve(), { onEnd: () => ended++ });
    expect(sing().playing).toBe("joyful");
    expect(sing().lyrics).toBe("my own words to sing");
    expect(sing().syllables.map((s) => s.text)).toEqual(["my", "own", "words", "to", "sing"]);
    expect(sing().cursor).toBe(2);
    // the syllable being sung, in the player's lyrics: the first, a little after the first beat
    planned({ type: "planned", id: 1, t0: voice.clock - 0.5, end: 0 });
    tickSinging();
    expect(sing().at).toBe(0);
    // sung to the end
    planned({ type: "planned", id: 1, t0: voice.clock - 1000, end: 0 });
    tickSinging();
    tickSinging();
    expect(sing().playing).toBeNull();
    expect(ended).toBe(1);
    // stopped: not reported as ended
    await playTune("joyful", MALE, () => Promise.resolve(), { onEnd: () => ended++ });
    stopSinging();
    expect(ended).toBe(1);
    // words typed during a tune stop it
    await playTune("joyful", MALE, () => Promise.resolve());
    sing().setLyrics("typed during the song");
    expect(sing().playing).toBeNull();
    expect(sing().lyrics).toBe("typed during the song");
  });

  test("changing the accent while a tune plays stops it and reads the lyrics in the new accent", async () => {
    voice = new WasmVoice(FS);
    const sing = useSing.getState;
    sing().setLang("es");
    sing().setDialect("neutro");
    sing().setLyrics("llave");
    expect(sing().syllables[0].onset[0].ipa).toBe("ʝ");
    await playTune("joyful", MALE, () => Promise.resolve());
    expect(sing().playing).toBe("joyful");
    sing().setDialect("rioplatense");
    expect(sing().playing).toBeNull();
    expect(sing().syllables[0].onset[0].ipa).toBe("ʃ");
    sing().setDialect("neutro");
    sing().setLang("en");
    sing().setTune("dreamy");
    sing().setLyrics("Hello there");
  });

  test("a run's hooks: no start for a run stopped while starting; a stop from anywhere is reported", async () => {
    // Video's clip lives in these: it once began recording for a start that had been cancelled
    voice = new WasmVoice(FS);
    const log: string[] = [];
    const hooks = { onStart: () => log.push("start"), onEnd: () => log.push("end"), onStop: () => log.push("stop") };
    let go!: () => void;
    const waiting = playTune("joyful", MALE, () => new Promise<void>((r) => (go = r)), hooks);
    stopSinging(); // the mode or body changed while audio was starting
    go();
    expect(await waiting).toBe(false);
    expect(log).toEqual([]);
    await playTune("joyful", MALE, () => Promise.resolve(), hooks);
    expect(log).toEqual(["start"]);
    stopSinging();
    expect(log).toEqual(["start", "stop"]);
    // a start that throws (the browser can't record): nothing is sung
    let scheduled = 0;
    const schedule = engineStub.schedule as typeof fakeEngine.schedule;
    engineStub.schedule = (plan: { gestures: Gesture[] }) => (scheduled++, schedule(plan));
    const failed = await playTune("joyful", MALE, () => Promise.resolve(), { onStart: () => { throw new Error("no recorder"); } }).catch(() => "threw");
    expect(failed).toBe("threw");
    expect(scheduled).toBe(0);
    expect(useSing.getState().playing).toBeNull();
    engineStub.schedule = schedule;
  });

  test("every demo song can be chosen and sings its own words a syllable to a note; the player's words come back with a mood", async () => {
    // #87's tunes menu left out the contributed demo songs ("Ночной ветер", Daisy Bell)
    const { DEMO_SONGS, MandarinLexicon } = await import("../src/wasm/engine.ts");
    const { TUNES } = await import("../src/song/tunes.ts");
    // 送别 is in Han characters, read with the lexicon the page fetches (/data/mandarin.txt.gz).
    // Bun has no DecompressionStream, so serve the file already inflated as the page would receive
    // it from a server that sends Content-Encoding: gzip. Put fetch back for the files after this one.
    const realFetch = globalThis.fetch;
    try {
      const lexicon = gunzipSync(readFileSync(new URL("../public/data/mandarin.txt.gz", import.meta.url))).toString();
      globalThis.fetch = (async () => new Response(lexicon)) as unknown as typeof fetch;
      await new MandarinLexicon().load(new URL("../public/data/mandarin.txt.gz", import.meta.url).href);
    } finally {
      globalThis.fetch = realFetch;
    }
    const melodies = TUNES.map((t) => JSON.stringify(t.phrases.flat()));
    for (const d of DEMO_SONGS) expect(melodies).toContain(JSON.stringify(d.notes.map(([m, b]) => [m, b])));
    const songs = TUNES.filter((t) => t.lyrics !== undefined);
    expect(songs.map((t) => t.name)).toContain("Ночной ветер");
    voice = new WasmVoice(FS);
    const sing = useSing.getState;
    let sent: { gestures: Gesture[] } | null = null;
    const schedule = engineStub.schedule as typeof fakeEngine.schedule;
    engineStub.schedule = (plan: { gestures: Gesture[] }) => ((sent = plan), schedule(plan));
    sing().setLyrics("my own words");
    for (const song of songs) {
      sing().setTune(song.id);
      expect(sing().lyrics).toBe(song.lyrics!);
      expect(await playTune(song.id, MALE, () => Promise.resolve())).toBe(true);
      expect(sent).not.toBeNull();
      // a syllable to each note: the n-th note is sung while the n-th syllable is lit
      const beat = 60 / song.bpm;
      const n = Math.min(5, song.phrases[0].length - 1);
      const start = song.phrases[0].slice(0, n).reduce((t, [, b]) => t + b * beat, 0.35);
      planned({ type: "planned", id: 1, t0: voice.clock - start - 0.01, end: 0 });
      tickSinging();
      expect(sing().at).toBe(n % sing().syllables.length);
      stopSinging();
    }
    sing().setTune("joyful");
    expect(sing().lyrics).toBe("my own words");
    // edited words are fitted to the song like any tune's
    sing().setTune(songs[0].id);
    sing().setLyrics("new words");
    expect(await playTune(songs[0].id, MALE, () => Promise.resolve())).toBe(true);
    stopSinging();
    engineStub.schedule = schedule;
    sing().setTune("dreamy");
    sing().setLyrics("Hello there");
  });

  test("Turkish lyrics: TR reads them and a tune sings them; a demo song is read as English, and the player's language comes back with a mood", async () => {
    const { TUNES } = await import("../src/song/tunes.ts");
    const { DEFAULT_LYRICS } = await import("../src/ui/singing.ts");
    voice = new WasmVoice(FS);
    const sing = useSing.getState;
    sing().setTune("joyful");
    sing().setLyrics(DEFAULT_LYRICS);
    // the opening words give way to Turkish's, and Turkish letters are read
    sing().setLang("tr");
    expect(sing().lyrics).toBe("Merhaba, ben havadan yapılmış bir sesim.");
    expect(sing().syllables.map((s) => s.text).slice(0, 5)).toEqual(["Mer", "ha", "ba", "ben", "ha"]);
    sing().setLyrics("çok güzel");
    expect(sing().syllables.map((s) => s.text)).toEqual(["çok", "gü", "zel"]);
    expect(await playTune("joyful", MALE, () => Promise.resolve())).toBe(true);
    expect(sing().syllables.map((s) => s.text)).toEqual(["çok", "gü", "zel"]);
    stopSinging();
    // a demo song in English brings its words, read as English
    const song = TUNES.find((t) => t.lyrics !== undefined && /^[ -~\s]*$/.test(t.lyrics))!;
    sing().setTune(song.id);
    expect(sing().lang).toBe("en");
    expect(sing().lyrics).toBe(song.lyrics!);
    sing().setTune("joyful");
    expect(sing().lang).toBe("tr");
    expect(sing().lyrics).toBe("çok güzel");
    sing().setLang("en");
    sing().setTune("dreamy");
    sing().setLyrics("Hello there");
  });

  test("empty lyrics sing the tune on la, highlighting nothing", async () => {
    voice = new WasmVoice(FS);
    const sing = useSing.getState;
    sing().setLyrics("");
    expect(await playTune("somber", MALE, () => Promise.resolve())).toBe(true);
    planned({ type: "planned", id: 1, t0: voice.clock - 0.5, end: 0 });
    tickSinging();
    expect(sing().at).toBe(-1);
    stopSinging();
    sing().setLyrics("Hello there");
  });

  test("a quick next note drops the last one's breath-out; leaving Sing cancels a pending ending", () => {
    voice = new WasmVoice(FS);
    useSing.getState().setVibrato(0);
    useSing.getState().setLyrics("cat dog");
    run(0.05);
    singNoteOn(50, 96, MALE);
    run(0.4);
    singNoteOff(50, MALE); // "cat": its /t/ and the breath-out are scheduled
    expect(gesturesOf().some((g) => g.label === "exhale")).toBe(true);
    run(0.02);
    singNoteOn(52, 96, MALE); // "dog" straight after
    expect(gesturesOf().some((g) => g.label === "exhale")).toBe(false);
    const d = run(0.4);
    expect(Math.min(...d.late(d.voicing))).toBeGreaterThan(0.5);
    singNoteOff(52, MALE); // "dog": its /g/ ending is scheduled...
    run(0.01);
    stopSinging(); // ...and the mode changes at once
    run(0.06);
    // the cancelled ending's breath is gone (the note's own breath is at the end of its 70 ms fade)
    expect(breathNow()).toBeLessThan(0.01);
  });

  test("overlapping endings all stay owned: a stop cancels every one", () => {
    voice = new WasmVoice(FS);
    useSing.getState().setLyrics("cats dogs");
    run(0.05);
    singNoteOn(50, 96, MALE);
    run(0.3);
    singNoteOff(50, MALE); // "cats": /ts/ and breath-out
    run(0.01);
    singNoteOn(52, 96, MALE);
    run(0.03);
    singNoteOff(52, MALE); // "dogs" released quickly, while the /ts/ is still going
    run(0.01);
    stopSinging();
    run(0.08);
    expect(breathNow()).toBeLessThan(0.01);
  });
});

test("the first note gets the chosen voice even before the next animation frame", async () => {
  // Save the real transport above, before installing the stand-in for the UI.
  const audio = new AudioEngine();
  const sent: unknown[] = [];
  Object.assign(audio, { node: { port: { postMessage: (m: unknown) => sent.push(m) } } });
  audio.setSource({ onset: -1, chest: 0.65, tissue: 1 });
  audio.setSource({ onset: 1 });
  audio.setArtic({ jaw: 0.3 }, true);
  audio.scheduleGestures([]);
  expect(sent).toEqual([
    { type: "artic", values: { jaw: 0.3 }, tipFree: true },
    { type: "source", values: { onset: 1, chest: 0.65, tissue: 1 } },
    expect.objectContaining({ type: "schedule", replace: false }),
  ]);
  sent.length = 0;
  audio.setSource({ f0: 150 });
  audio.setBody(MALE);
  audio.setSource({ natural: 1 });
  audio.schedule({ gestures: [], segments: [], end: 0 });
  audio.setSource({ f0: 220 });
  audio.gate(1);
  // A later dial turn still reaches the next frame, without resending earlier values.
  audio.setSource({ pressure: 7 });
  await Bun.sleep(35);
  expect(sent).toEqual([
    { type: "source", values: { f0: 150 } },
    { type: "body", body: MALE },
    { type: "source", values: { natural: 1 } },
    expect.objectContaining({ type: "schedule", replace: true }),
    { type: "source", values: { f0: 220 } },
    { type: "gate", level: 1 },
    { type: "source", values: { pressure: 7 } },
  ]);
});

describe("playing immediately after turning a build dial", () => {
  test("Play keeps the key's pitch when the build timer would have fired", async () => {
    const { useStore } = await import("../src/ui/store.ts");
    const before = useStore.getState();
    const events: string[] = [];
    engineStub.setBody = () => events.push("body");
    engineStub.setSource = () => events.push("pitch");
    try {
      useStore.setState({ started: true, mode: "play", body: MALE, heldNotes: [] });
      before.setBuild({ tube: 1.1 });
      void before.start();
      before.noteOn(60);
      await Bun.sleep(300);
      expect(events).toEqual(["body", "pitch"]);
      expect(useStore.getState().source.f0).toBeCloseTo(midiToHz(60));
    } finally {
      before.noteOff(60);
      delete engineStub.setBody;
      delete engineStub.setSource;
      useStore.setState(before);
    }
  });

  test("a pending Take is in the voice before the key and never cuts it off", async () => {
    const { useStore } = await import("../src/ui/store.ts");
    const st = useStore.getState;
    const before = st();
    const old = useSing.getState();
    voice = new WasmVoice(FS);
    const sent: string[] = [];
    engineStub.setBody = (b: { take: number }) => sent.push("take " + b.take);
    engineStub.scheduleGestures = (gs: Gesture[]) => {
      sent.push("note");
      fakeEngine.scheduleGestures(gs);
    };
    try {
      useStore.setState({ started: true, mode: "sing", body: MALE });
      useSing.getState().setLyrics("あ い");
      st().setBuild({ take: 23 });
      st().setBuild({ take: 24 });
      st().noteOn(60);
      // Moving less than one step, or pushing a dial past its stop, sends the same
      // setting. Neither an explicit Take nor an implicit default should cut off a key.
      st().setBuild({ take: 24 });
      st().setBuild({ thickness: 1 });
      await Bun.sleep(300);
      expect(sent).toEqual(["take 24", "note"]);
      expect(useSing.getState().cursor).toBe(1);
      expect(useSing.getState().playing).toBeNull();
      run(0.2);
      expect(breathNow()).toBeGreaterThan(0.5);
    } finally {
      st().noteOff(60);
      stopSinging();
      delete engineStub.setBody;
      engineStub.scheduleGestures = fakeEngine.scheduleGestures;
      useStore.setState(before);
      useSing.setState(old);
    }
  });

  test("the tune and its recording own the new body before waiting for audio", async () => {
    const { commitBuild, useStore } = await import("../src/ui/store.ts");
    const before = useStore.getState();
    const old = useSing.getState();
    const events: string[] = [];
    engineStub.setBody = () => events.push("body");
    voice = new WasmVoice(FS);
    try {
      useStore.setState({ started: true, mode: "sing", body: MALE });
      useSing.getState().setLang("tr");
      useSing.getState().setLyrics("a");
      before.setBuild({ thickness: 1.2 });
      const started = await playTune("dreamy", commitBuild(), async () => {
        events.push("ready");
        await Bun.sleep(300);
      }, { onStart: () => events.push("start"), onStop: () => events.push("stop") });
      expect(started).toBe(true);
      expect(events).toEqual(["body", "ready", "start"]);
      stopSinging();
      expect(events).toEqual(["body", "ready", "start", "stop"]);
    } finally {
      stopSinging();
      delete engineStub.setBody;
      useStore.setState(before);
      useSing.setState(old);
    }
  });
});

describe("keys pressed before the audio has started", () => {
  test("the latest of a held key and a tune wins during audio startup", async () => {
    const { useStore, commitBuild } = await import("../src/ui/store.ts");
    const before = useStore.getState();
    const old = useSing.getState();
    voice = new WasmVoice(FS);
    try {
      old.setLang("tr");
      old.setLyrics("a e");
      for (const keyFirst of [true, false]) {
        useStore.setState({ started: false, mode: "sing", body: MALE, heldNotes: [] });
        old.setCursor(0);
        const key = () => {
          void before.start();
          before.noteOn(60);
        };
        if (keyFirst) key();
        const tune = playTune("dreamy", commitBuild(), async () => {
          await before.start();
          if (!useStore.getState().started) throw new Error("no audio");
        });
        if (!keyFirst) key();
        startAudio();
        expect(await tune).toBe(keyFirst);
        expect(useSing.getState().cursor).toBe(keyFirst ? 0 : 1);
        before.noteOff(60);
        stopSinging();
      }
    } finally {
      before.noteOff(60);
      stopSinging();
      useStore.setState(before);
      useSing.setState(old);
    }
  });

  test("only the press still down sings, once, and not after the body changed", async () => {
    const { useStore } = await import("../src/ui/store.ts");
    voice = new WasmVoice(FS);
    useStore.setState({ started: false, mode: "play" });
    useStore.getState().setMode("sing");
    useSing.getState().setLyrics("one two three");
    let scheduled = 0;
    const sg = engineStub.scheduleGestures as typeof fakeEngine.scheduleGestures;
    engineStub.scheduleGestures = (gs: Gesture[], lead?: number) => (scheduled++, sg(gs, lead));
    const st = useStore.getState();
    // The pending build must commit before the first press waits on audio.
    st.setBuild({ take: 12 });
    // press, release and press again while audio starts: one note, one syllable
    st.noteOn(50);
    st.noteOff(50);
    st.noteOn(50);
    startAudio();
    await new Promise((r) => setTimeout(r, 0));
    await new Promise((r) => setTimeout(r, 0));
    expect(useStore.getState().started).toBe(true);
    expect(scheduled).toBe(1);
    expect(useSing.getState().cursor).toBe(1);
    useStore.getState().noteOff(50);

    // a press waiting for audio is dropped by a body change
    useStore.setState({ started: false });
    scheduled = 0;
    const before = useSing.getState().cursor;
    useStore.getState().noteOn(52);
    useStore.getState().setBody({ female: 1, child: 0 });
    startAudio();
    await new Promise((r) => setTimeout(r, 0));
    await new Promise((r) => setTimeout(r, 0));
    expect(scheduled).toBe(0);
    expect(useSing.getState().cursor).toBe(before);

    // Turning a dial after pressing also invalidates the old press, even if
    // audio starts before the dial's timer fires.
    useStore.setState({ started: false });
    st.noteOn(53);
    st.setBuild({ take: 13 });
    startAudio();
    await st.start();
    expect(scheduled).toBe(0);
    st.noteOff(52);
    st.noteOff(53);
    st.setBody(MALE);
    engineStub.scheduleGestures = sg;
  });
});

describe("settings that belong to one tab stay in it", () => {
  const sent: { source: Record<string, unknown>[]; artic: Record<string, unknown>[] } = { source: [], artic: [] };
  const recording = async () => {
    const { useStore } = await import("../src/ui/store.ts");
    const { beatReady } = await import("../src/wasm/engine.ts");
    engineStub.setSource = (v: Record<string, unknown>) => void sent.source.push(v);
    engineStub.setArtic = (v: Record<string, unknown>) => void sent.artic.push(v);
    useStore.setState({ mode: "play", started: true, body: MALE });
    useStore.getState().setSource({ voiced: true });
    sent.source.length = sent.artic.length = 0;
    return { st: useStore.getState, beatReady };
  };
  const done = () => {
    delete engineStub.setSource;
    delete engineStub.setArtic;
  };

  test("web singers apply source and score settings together, and the source stays in Sing", async () => {
    const { st } = await recording();
    const sing = useSing.getState;
    const before = sing();
    try {
      expect(useSing.getInitialState().style).toBe("solo");
      st().setMode("sing");
      for (const style of ["opera", "sacred", "choral", "classical", "pop", "kayo", "anime", "solo", "enka"]) {
        sing().setStyle(style);
        expect(sing().style).toBe(style);
        expect(sing().natural).toBeGreaterThan(0);
        expect(sing().support).toBeGreaterThan(0);
        expect(sing().vibratoShape).toBeGreaterThan(0);
        expect(sent.source.at(-1)?.natural).toBe(sing().natural);
      }
      expect(sing().kobushi).toBeGreaterThan(0);
      sing().setNatural(0.37);
      expect(sent.source.at(-1)?.natural).toBe(0.37);
      expect(sing()).toMatchObject({ onset: 0, chest: 0, inhale: 0 });
      sing().setOnset(-0.6);
      sing().setChest(0.7);
      expect(sent.source.at(-1)).toMatchObject({ onset: -0.6, chest: 0.7 });
      st().setMode("speak");
      expect(sent.source.at(-1)).toMatchObject({ natural: 0, lungSupport: 0, vibratoPulse: 0, onset: 0, chest: 0 });
      st().setMode("sing");
      expect(sent.source.at(-1)).toMatchObject({ natural: 0.37, onset: -0.6, chest: 0.7 });
      sing().setStyle("speech");
      expect(sing()).toMatchObject({ natural: 0, support: 0, kobushi: 0, vibratoShape: 0 });
      expect(sent.source.at(-1)?.natural).toBe(0);
    } finally {
      st().setMode("play");
      useSing.setState(before);
      done();
    }
  });

  test("switching tissue during a held note sends a source change, limited to Sing and restored on return", async () => {
    const { st } = await recording();
    const sing = useSing.getState;
    const before = sing();
    try {
      const neutral = { upperMass: 1, foldCoupling: 1, foldDamping: 1, restGap: 1, foldAsymmetry: 0, abdomen: 0.35, larynxHeight: 0, pharynxWidth: 1 };
      const custom = { upperMass: 0.84, foldCoupling: 1.17, foldDamping: 1.04, restGap: 1.29, foldAsymmetry: 0.09, abdomen: 0.46, larynxHeight: -0.68, pharynxWidth: 1.22 };
      expect(useSing.getInitialState().tissue).toBe(0);
      expect(useSing.getInitialState().mechanics).toEqual(neutral);
      st().setMode("sing");
      st().noteOn(60);
      sing().setTissue(true);
      expect(sent.source.at(-1)?.tissue).toBe(1);
      for (const key of Object.keys(custom) as (keyof typeof custom)[]) {
        sing().setMechanic(key, custom[key]);
        expect(sent.source.at(-1)?.[key]).toBe(custom[key]);
      }
      expect(sent.source.at(-1)).toMatchObject(custom);
      expect(st().heldNotes).toContain(60);
      st().noteOff(60);
      sing().setStyle("pop");
      expect(sing().tissue).toBe(1);
      for (const mode of ["play", "speak", "beatbox", "bestiary"] as const) {
        st().setMode(mode);
        expect(sent.source.at(-1)).toMatchObject({ tissue: 0, ...neutral });
        st().setMode("sing");
        expect(sent.source.at(-1)).toMatchObject({ tissue: 1, ...custom });
      }
      rebuilt();
      expect(sent.source.at(-1)).toMatchObject({ tissue: 1, ...custom });
      sing().setTissue(false);
      expect(sent.source.at(-1)).toMatchObject({ tissue: 0, ...neutral, larynxHeight: -0.68, pharynxWidth: 1.22 });
      sing().setTissue(true);
      expect(sent.source.at(-1)).toMatchObject({ tissue: 1, ...custom });
    } finally {
      st().setMode("play");
      useSing.setState(before);
      done();
    }
  });

  test("Play's Whisper doesn't make Speak or Sing voiceless, and Play whispers again on return", async () => {
    const { st } = await recording();
    st().setSource({ voiced: false });
    st().setMode("speak");
    expect(st().source.voiced).toBe(true);
    expect(sent.source.at(-1)).toEqual({ voiced: true });
    st().setMode("sing");
    expect(st().source.voiced).toBe(true);
    st().setMode("play");
    expect(st().source.voiced).toBe(false);
    expect(sent.source.at(-1)).toEqual({ voiced: false });
    done();
  });

  test("Whisper is kept through Bestiary and Beatbox too, and left alone when off", async () => {
    const { st } = await recording();
    st().setSource({ voiced: false });
    st().setMode("bestiary");
    st().setMode("beatbox");
    expect(st().source.voiced).toBe(true);
    st().setMode("play");
    expect(st().source.voiced).toBe(false);
    st().setSource({ voiced: true });
    sent.source.length = 0;
    st().setMode("speak");
    st().setMode("play");
    expect(st().source.voiced).toBe(true);
    expect(sent.source.filter((v) => "voiced" in v)).toEqual([]);
    done();
  });

  test("leaving Beatbox puts back the pose from before it", async () => {
    const { st, beatReady } = await recording();
    st().setArtic({ jaw: 0.9, lipAp: 1.2, lipProt: 0.3 }, false);
    const before = { ...st().artic };
    st().setMode("beatbox");
    const ready = beatReady(MALE);
    expect(st().artic.jaw).toBeCloseTo(ready.jaw!, 6);
    expect(st().artic.lipAp).toBeCloseTo(ready.lipAp!, 6);
    st().setMode("play");
    expect(st().artic).toEqual(before);
    expect(st().tipFree).toBe(false);
    expect(sent.artic.at(-1)).toEqual(before);
    done();
  });

  test("a pose dragged inside Beatbox doesn't follow the player out either", async () => {
    const { st } = await recording();
    st().setArtic({ jaw: 0.7, lipAp: 0.8 }, true);
    const before = { ...st().artic };
    st().setMode("beatbox");
    st().setArtic({ jaw: 0.2, tbY: 2 });
    st().setMode("speak");
    expect(st().artic).toEqual(before);
    done();
  });
});

describe("a main button pressed before the audio is up", () => {
  const store = async () => (await import("../src/ui/store.ts")).useStore;
  const failing = () => Promise.reject(new Error("no audio device"));

  test("Breathe breathes once the audio starts, but not in a tab switched to meanwhile", async () => {
    const useStore = await store();
    const st = useStore.getState;
    useStore.setState({ started: false, mode: "play", hold: false });
    let pending = st().toggleBreath();
    startAudio();
    await pending;
    expect(st().hold).toBe(true);
    st().setHold(false);
    // a tab switched to meanwhile (Sing breathes by itself: a held breath would drone), and away
    // and back again: the press belonged to the Play the player left
    for (const away of [["sing"], ["sing", "play"]] as const) {
      useStore.setState({ started: false, mode: "play", hold: false });
      pending = st().toggleBreath();
      for (const m of away) st().setMode(m);
      startAudio();
      await pending;
      expect(st().hold).toBe(false);
    }
  });

  test("a second press of Breathe while the audio starts turns it off again", async () => {
    const useStore = await store();
    const st = useStore.getState;
    useStore.setState({ started: false, mode: "bestiary", hold: false });
    const first = st().toggleBreath();
    const second = st().toggleBreath();
    startAudio();
    await Promise.all([first, second]);
    expect(st().hold).toBe(false);
    useStore.setState({ mode: "play" });
  });

  test("Speak says nothing if the tab or the body changed while the audio started or the dictionary loaded (an audio rebuilt meanwhile isn't a stop)", async () => {
    const useStore = await store();
    const { g2p, speakText, speakingNow } = await import("../src/ui/speech.ts");
    const st = useStore.getState;
    voice = new WasmVoice(FS);
    let scheduled = 0;
    const schedule = engineStub.schedule as typeof fakeEngine.schedule;
    // each plan its own id, as the engine gives them
    engineStub.schedule = (plan: { gestures: Gesture[] }) => (schedule(plan), ++scheduled);
    const load = g2p.load;
    const source = st().source;
    let loaded!: () => void;
    /** requests waiting for the dictionary now */
    let asked = 0;
    const loading = () => {
      const dictionary = new Promise<void>((r) => (loaded = r));
      g2p.load = () => (asked++, dictionary.then(() => void asked--));
    };
    const say = (ready?: () => Promise<void>, ipa = false) => speakText(ipa ? "həˈloʊ" : "Hello there.", { ipa, lang: "en", body: MALE, rate: 1, f0: 110 }, ready);

    // the dictionary still loading when the player leaves Speak, or picks another body in it
    for (const away of [() => st().setMode("sing"), () => st().setBody({ female: 1, child: 0 })]) {
      useStore.setState({ started: true, mode: "speak", body: MALE });
      loading();
      const waiting = say();
      await null; // past the audio (already up) and into the dictionary
      expect(asked).toBe(1);
      away();
      loaded();
      expect(await waiting).toBeNull();
    }
    // the audio still starting when the player leaves Speak (IPA: no dictionary to wait for after it)
    useStore.setState({ started: false, mode: "speak", body: MALE });
    let go!: () => void;
    const starting = say(() => new Promise<void>((r) => (go = r)), true);
    st().setMode("sing");
    go();
    expect(await starting).toBeNull();
    expect(scheduled).toBe(0);

    // left alone it speaks, once; a second press while the first waits is the one that speaks
    useStore.setState({ started: true, mode: "speak" });
    loading();
    const first = say();
    await null;
    expect(asked).toBe(1);
    const second = say();
    loaded();
    expect(await first).toBeNull();
    expect(await second).not.toBeNull();
    expect(scheduled).toBe(1);

    // the audio rebuilt lighter while the dictionary loads (a slow device does both): the player
    // stopped nothing, so it's said, on the new engine
    loading();
    const meanwhile = say();
    await null;
    expect(asked).toBe(1);
    rebuilt();
    loaded();
    expect(await meanwhile).not.toBeNull();
    expect(scheduled).toBe(2);
    expect(speakingNow()).toBe(true);
    // and a rebuild while it's said ends it, as before: the old engine's score is gone
    rebuilt();
    expect(speakingNow()).toBe(false);

    st().setMode("play");
    useStore.setState({ source });
    g2p.load = load;
    engineStub.schedule = schedule;
  });

  test("a failed start leaves Breathe off and the beat stopped, so the buttons offer a retry", async () => {
    const useStore = await store();
    const start = engineStub.start;
    engineStub.start = failing;
    useStore.setState({ started: false, mode: "play", hold: false });
    await useStore.getState().toggleBreath();
    expect(useStore.getState().hold).toBe(false);
    expect(useStore.getState().startError).toBe("no audio device");
    useStore.getState().setMode("beatbox");
    useStore.getState().setBeatPlaying(true);
    await new Promise((r) => setTimeout(r, 0));
    expect(useStore.getState().beat.playing).toBe(false);
    engineStub.start = start;
    useStore.setState({ startError: null });
  });
});
