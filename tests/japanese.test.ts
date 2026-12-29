// The web app's Sing reads lyrics through the wasm engine's own front-end list, not the Rust
// `lyrics_to_syllables`: kana missing from that list would be silently skipped in the browser
// while the cargo tests still pass (the sounds themselves are tested in crates/chimera/tests/japanese.rs).
import { describe, expect, test } from "bun:test";
import { initEngine } from "./harness.ts";

await initEngine();
const { hasKana, japanesePhrases, lyricsToSyllables, planPhrases, planSong, DEMO_SONGS } = await import("../src/wasm/engine.ts");

describe("Japanese lyrics in the web app", () => {
  test("kana are sung one note per mora, beside Latin and Hangul words", () => {
    const s = lyricsToSyllables("さくら、がっこう 빵야 hello");
    expect(s.slice(0, 7).map((x) => x.text)).toEqual(["さ", "く", "ら", "が", "っ", "こ", "う"]);
    expect(s[2]!.phraseEnd).toBe(true);
    expect(s[3]!.coda).toEqual([]);
    expect(s[4]!.melisma).toBe(true); // っ is a note: the vowel goes on into it
    expect(s[5]!.onset[0]!.dur).toBeGreaterThan(0.3); // and the k after it is held
    expect(s[6]!.melisma).toBe(true); // こう sings oo
    expect(s.slice(7, 9).map((x) => x.text)).toEqual(["빵", "야"]);
    expect(s.length).toBeGreaterThan(9);
  });

  test("a pickup after a rest leaves room for the previous vowel", () => {
    const body = { female: 0, child: 0 };
    const options = { body, t0: 1, bpm: 120, natural: 1, vibrato: 0 };
    const [a, sa] = lyricsToSyllables("あさ");
    const note = { syl: sa!, midi: 60, beats: 0.6 };
    const p = planSong([note], { ...options, previousBeat: 0.88 });
    const joined = planSong(
      [{ syl: { ...a!, phraseEnd: true }, midi: 60, beats: 0.24 }, note],
      { ...options, t0: 0.88 },
    );
    expect(p.segments[0]!.t0).toBeCloseTo(1 - 0.12 * 0.45, 8);
    expect(p.segments[0]!.t0).toBeCloseTo(joined.segments[1]!.t0, 8);
    // Voicing lags the vowel segment. Its lead shrinks with the consonant.
    expect(p.segments[1]!.t0).toBeCloseTo(joined.segments[2]!.t0, 8);
    expect(p.segments[1]!.t0).toBeLessThan(1);
    // The first beat can be closer to zero than the usual 62 ms
    // preparatory lead. The pickup still shares that short interval.
    for (const t0 of [0.06, 0.063]) {
      const early = planSong([note], { ...options, t0, previousBeat: 0 });
      expect(early.segments[0]!.t0).toBeCloseTo(t0 * 0.55, 8);
    }
    const alone = planSong([note], options);
    expect(alone.segments[0]!.t0).toBeLessThan(0.88);
    expect(planSong([note], { ...options, previousBeat: 0.3 })).toEqual(alone);
    const timed = { ...note, syl: { ...sa!, onset: [{ ...sa!.onset[0]!, dur: 0.095 }] } };
    expect(planSong([timed], { ...options, previousBeat: 0.88 })).toEqual(planSong([timed], options));
  });

  test("kana read the same whichever language Latin script is in (EN/TR)", () => {
    const text = "さくら、がっこう かんぱい";
    expect(lyricsToSyllables(text, "tr")).toEqual(lyricsToSyllables(text, "en"));
  });

  test("ん is a note of its own, a hum on the nasal of what follows", () => {
    const s = lyricsToSyllables("かんぱい");
    expect(s.map((x) => x.text)).toEqual(["か", "ん", "ぱ", "い"]);
    expect(s[1]!.nucleus.ipa).toBe("m");
    expect(s[1]!.onset).toEqual([]);
    expect(s[0]!.coda[0]!.ipa).toBe("m");
    expect(s[0]!.closing).toBeGreaterThan(0);
  });

  test("the demo song reads to one syllable per note", () => {
    const song = DEMO_SONGS.find((d) => d.name === "さくら さくら")!;
    expect(lyricsToSyllables(song.lyrics).length).toBe(song.notes.length);
  });
});

describe("Japanese speech in the web app", () => {
  test("kana are known as Japanese, whatever Latin script is read as", () => {
    expect(["さくら", "サクラ", "ｻｸﾗ", "hello です"].map(hasKana)).toEqual([true, true, true, true]);
    expect(["hello", "你好", "안녕"].map(hasKana)).toEqual([false, false, false]);
  });

  test("a sentence is planned, its last す whispered and its pitch the front end's own", () => {
    const phrases = japanesePhrases("は'しです。");
    expect(phrases.length).toBe(1);
    const segs = phrases[0]!.segments;
    expect(segs.at(-1)!.devoiced).toBe(true);
    const tones = segs.flatMap((s) => (s.tone === undefined ? [] : [s.tone]));
    expect(tones[0]!).toBeGreaterThan(tones[1]! + 3); // は high, し low
    const plan = planPhrases(phrases, { body: { female: 1, child: 0 }, t0: 0, f0: 205 });
    expect(plan.end).toBeGreaterThan(0.5);
    expect(plan.gestures.length).toBeGreaterThan(10);
  });
});
