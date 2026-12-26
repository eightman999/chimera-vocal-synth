import { describe, expect, test } from "bun:test";
import { BODY_CHILD, BODY_FEMALE, BODY_MALE, VOICE_TYPES, STYLES, DEFAULT_SOURCE, airwayModel, dropAirwayModel } from "../src/wasm/engine.ts";
import { bodyKey, defaultF0, presetOf, PRESETS, rangeOf, sameBody } from "../src/ui/body.ts";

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
  test("the comfortable range shown is the engine's: the body's own, a build's, a blend's, and one that was set", () => {
    expect(rangeOf(PRESETS.male)).toEqual(BODY_MALE.range);
    expect(rangeOf(PRESETS.female)).toEqual(BODY_FEMALE.range);
    expect(rangeOf(PRESETS.child)).toEqual(BODY_CHILD.range);
    const bodies = [...VOICE_TYPES.map((t) => t.body), { female: 0.4, child: 0.2, folds: 1.2 }, { ...PRESETS.male, high: 70 }, { ...PRESETS.female, low: 60, high: 61 }];
    for (const b of bodies) {
      const m = airwayModel(b, 48000);
      rangeOf(b).forEach((x, i) => expect(x).toBeCloseTo(m.body.range[i], 9));
      dropAirwayModel(m);
    }
    expect(bodyKey({ ...PRESETS.male, high: 70 })).not.toBe(bodyKey(PRESETS.male));
  });
});
