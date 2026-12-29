import { expect, test } from "bun:test";
import { measureVowel, vowelMeter } from "../src/song/vowelMeasure.ts";

const tau = 2 * Math.PI;
const signal = (rate: number, seconds: number, wave: (t: number) => number) =>
  Float32Array.from({ length: Math.round(rate * seconds) }, (_, i) => wave(i / rate));

function noise() {
  let seed = 123;
  return () => {
    seed = (1664525 * seed + 1013904223) >>> 0;
    return seed / 2 ** 31 - 1;
  };
}

test("pitch and original sample indices across rates, levels and voice range", () => {
  for (const [rate, hz, level] of [
    [16000, 80, 0.8], [22050, 140.4, 0.05], [44100, 261.63, 0.3],
    [48000, 386, 0.0005], [96000, 600, 0.4],
  ]) {
    const pcm = signal(rate, 0.45, t => 0.015 + level * Math.sin(tau * hz * t));
    const original = pcm.slice();
    const m = measureVowel(pcm, rate);
    expect(Math.abs(m.hz / hz - 1)).toBeLessThan(0.003);
    expect(m.start).toBeGreaterThanOrEqual(0);
    expect(m.end).toBeLessThanOrEqual(pcm.length);
    expect((m.end - m.start) / rate).toBeCloseTo(0.2, 2);
    expect(pcm).toEqual(original);
  }
});

test("the second harmonic can dominate, even with the fundamental missing", () => {
  for (const [rate, hz, h1, h3] of [
    [44100, 103.1, 0.07, 0], [44100, 233, 0, 0.1], [44100, 479, 0.1, 0.2],
    // These high pitches gave spurious subharmonics when decimated below 10 kHz.
    [16000, 484, 0.07, 0], [44100, 536, 0, 0.14], [48000, 580, 0.07, 0],
  ]) {
    const pcm = signal(rate, 0.6, t => {
      const p = tau * hz * t;
      return h1 * Math.sin(p) + 0.7 * Math.sin(2 * p) + h3 * Math.sin(3 * p);
    });
    expect(Math.abs(measureVowel(pcm, rate).hz / hz - 1)).toBeLessThan(0.004);
  }
});

test("the first strong peak can still lose to a full period just outside the tie", () => {
  // The 320 Hz peak comes close to one. Only the second of these 160 Hz
  // components makes the later peak better by more than the tie tolerance.
  const rate = 16000;
  for (const [level, expected] of [[0.049, 320], [0.051, 160]]) {
    const pcm = signal(rate, 0.6, t => {
      const p = tau * 160 * t;
      return level * Math.sin(p) + Math.sin(2 * p);
    });
    expect(Math.abs(measureVowel(pcm, rate).hz - expected)).toBeLessThan(0.02);
  }
});

test("a short held vowel near the end of an eight second recording", () => {
  const rate = 96000;
  const pcm = signal(rate, 8, t => t < 7.71 ? 0 : 0.02 * Math.sin(tau * 135 * t));
  const m = measureVowel(pcm, rate);
  expect(m.start / rate).toBeGreaterThanOrEqual(7.7);
  expect(m.end).toBeLessThanOrEqual(pcm.length);
  expect(Math.abs(m.hz - 135)).toBeLessThan(0.2);
});

test("choose the held vowel within padding, a noisy attack and a noisy release", () => {
  const rate = 44100, random = noise();
  const pcm = signal(rate, 1.1, t => {
    if (t < 0.24 || t > 0.86) return 0;
    if (t < 0.32 || t > 0.78) return random();
    const p = tau * 182 * t + (182 * 0.032 / 5) * Math.sin(tau * 5 * t);
    return 0.09 * Math.sin(p) + 0.15 * Math.sin(2 * p) + 0.015 * random();
  });
  const m = measureVowel(pcm, rate);
  expect(m.start / rate).toBeGreaterThanOrEqual(0.31);
  expect(m.end / rate).toBeLessThanOrEqual(0.79);
  expect(Math.abs(m.hz / 182 - 1)).toBeLessThan(0.01);
});

test("a reused meter forgets loud hops, rejected inputs and filter history", () => {
  const hz = 48000, n = hz / 2;
  const meter = vowelMeter(n, hz);
  const early = signal(hz, 0.5, (t) => t < 0.25 ? Math.sin(tau * 220 * t) : 0);
  const late = signal(hz, 0.5, (t) => t > 0.25 ? 0.01 * Math.sin(tau * 140 * t) : 0);
  const invalid = early.slice();
  invalid[n - 1] = NaN;
  expect(meter(early)).toEqual(measureVowel(early, hz));
  expect(() => meter(invalid)).toThrow();
  expect(() => meter(late.subarray(1))).toThrow();
  expect(meter(late)).toEqual(measureVowel(late, hz));
  expect(() => meter(new Float32Array(n))).toThrow();
  expect(meter(early)).toEqual(measureVowel(early, hz));
});

test("reject silence, DC, white noise, isolated bursts and a rapid pitch sweep", () => {
  const random = noise();
  for (const wave of [
    () => 0, () => 0.4, random,
    (t: number) => t % 0.25 < 0.12 ? Math.sin(tau * 200 * t) : 0,
    (t: number) => Math.sin(tau * (130 * t + 350 * t * t)),
  ]) {
    expect(() => measureVowel(signal(16000, 0.6, wave), 16000)).toThrow();
  }
});

test("non-finite input fails even past a usable vowel in the last partial frame", () => {
  const pcm = signal(48000, 0.551, t => Math.sin(tau * 150 * t));
  for (const value of [NaN, Infinity, -Infinity]) {
    pcm[pcm.length - 1] = value;
    expect(() => measureVowel(pcm, 48000)).toThrow();
  }
});
