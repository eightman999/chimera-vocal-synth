import { describe, expect, test } from "bun:test";
import { initEngine } from "./harness.ts";
import { bodyKey, defaultF0, presetOf, PRESETS, rangeOf, sameBody } from "../src/ui/body.ts";

await initEngine();
const { BODY_CHILD, BODY_FEMALE, BODY_MALE, VOICE_TYPES, STYLES, DEFAULT_SOURCE, airwayModel, dropAirwayModel } = await import("../src/wasm/engine.ts");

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
  test("the anatomy and take reach the same person the UI caches", () => {
    const plain = { ...PRESETS.female, thickness: 1, tube: 1, fossa: 1, take: 0 };
    expect(sameBody(plain, PRESETS.female)).toBe(true);
    for (const [key, value] of Object.entries({ thickness: 1.15, tube: 0.93, fossa: 0.84, take: 4 })) {
      const person = { ...plain, [key]: value };
      expect(sameBody(person, plain)).toBe(false);
      expect(defaultF0(person)).toBe(defaultF0(plain));
      const m = airwayModel(person, 48000);
      expect(m.body).toMatchObject({ [key]: value });
      dropAirwayModel(m);
    }
  });
  test("the head draws the fold thickness used in the airway", async () => {
    const { VoiceModel } = await import("../src/ui/analysis.ts");
    const { NEUTRAL } = await import("../src/wasm/engine.ts");
    const { buildProfile } = await import("../src/ui/render/profile.ts");
    const outline = (thickness: number) => {
      const m = new VoiceModel({ ...PRESETS.child, size: 0.8, thickness }, 48000);
      try {
        const [base, edge, top] = buildProfile(m, m.frame(NEUTRAL), NEUTRAL).folds[0];
        expect(edge.y).toBeGreaterThan(base.y);
        return { height: top.y - base.y, width: edge.x - base.x };
      } finally {
        m.dispose();
      }
    };
    const thin = outline(0.7), thick = outline(1.3);
    expect(thick.height / thin.height).toBeCloseTo(1.3 / 0.7, 7);
    expect(thick.width).toBe(thin.width);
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
