import { describe, expect, test } from "bun:test";
import { VOICE_TYPES, STYLES, DEFAULT_SOURCE, airwayModel, dropAirwayModel } from "../src/wasm/engine.ts";
import { bodyKey, defaultF0, presetOf, PRESETS, sameBody } from "../src/ui/body.ts";

describe("voice types", () => {
  test("each names a style and only source values the UI knows", () => {
    expect(VOICE_TYPES.length).toBeGreaterThan(8);
    for (const t of VOICE_TYPES) {
      expect(STYLES).toContain(t.style);
      for (const k of Object.keys(t.source)) expect(Object.keys(DEFAULT_SOURCE)).toContain(k);
    }
  });
  test("a build makes another body, and a plain one is the preset", () => {
    expect(sameBody({ ...PRESETS.male, size: 1, throat: 1, folds: 1, sinuses: 0 }, PRESETS.male)).toBe(true);
    const bass = VOICE_TYPES.find((t) => t.id === "bass")!.body;
    expect(presetOf(bass)).toBe("male");
    expect(sameBody(bass, PRESETS.male)).toBe(false);
    expect(bodyKey(bass)).not.toBe(bodyKey(PRESETS.male));
    expect(defaultF0(bass)).toBeCloseTo(110 / bass.folds!, 9);
    const m = airwayModel(bass, 48000);
    expect(m.body.scale).toBeCloseTo(bass.size!, 9);
    dropAirwayModel(m);
  });
});
