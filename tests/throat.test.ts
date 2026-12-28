import { expect, test } from "bun:test";
import { initEngine } from "./harness.ts";

await initEngine();
const { VoiceModel } = await import("../src/ui/analysis.ts");
const { NEUTRAL } = await import("../src/wasm/engine.ts");
const { REFERENCES, throatPose } = await import("../src/ui/throat.ts");

test("the change at the survey slice is an area ratio, including pose and taper", () => {
  for (const body of [
    { female: 0, child: 0 }, { female: 1, child: 0 },
    { female: 0, child: 1, size: 0.8, throat: 0.8 }, { female: 0.4, child: 0, size: 1.2, throat: 1.2 },
  ]) {
    const m = new VoiceModel(body, 48000);
    try {
      for (const ref of REFERENCES) {
        const pose = throatPose(m, ref)!;
        const { pharynxWidth, larynxHeight } = pose.shape;
        expect(pharynxWidth).toBeLessThanOrEqual(1.3);
        expect(pharynxWidth).toBeGreaterThanOrEqual(0.75);
        let totalArea = 0, totalHeight = 0;
        for (const ipa of "aeiou") {
          const a = { ...NEUTRAL, ...m.vowels.find(v => v.ipa === ipa)!.artic };
          // Sample the actual result independently of the inverse.
          const sample = (height: number, width: number) => {
            const f = m.frame({ ...a, larynx: Math.min(1.6, Math.max(-1.6, a.larynx + height)) }, width);
            const mm = f.glottis.y * 10;
            for (let i = 1; i < f.grid.length; i++) {
              const x = f.grid[0].s + m.bodyParams.scale * 9.765 / 10;
              const p = f.grid[i - 1], q = f.grid[i];
              if (q.s >= x) return { mm, area: (p.area * (q.s - x) + q.area * (x - p.s)) / (q.s - p.s) };
            }
            throw Error("section missing");
          };
          const base = sample(0, 1), placed = sample(larynxHeight, pharynxWidth);
          totalArea += placed.area / base.area;
          totalHeight += placed.mm - base.mm;
        }
        expect(totalArea / 5).toBeCloseTo(pose.ratio, 6);
        expect(totalHeight / 5).toBeCloseTo(pose.mm, 6);
        if (m.bodyParams.scale === 1) {
          expect(pose.mm).toBeCloseTo(ref.deltaMm, 5);
          expect(pose.ratio).toBeCloseTo(ref.ratio, 6);
          expect(Math.abs(pharynxWidth - ref.ratio)).toBeGreaterThan(0.02);
        }
      }
    } finally {
      m.dispose();
    }
  }
});

test("the rising example averages all five vowels and a large request reports only the attainable change", () => {
  expect(REFERENCES[1].deltaMm).toBeCloseTo((8 + 8 - 1 + 8 + 16) / 5, 8);
  const m = new VoiceModel({ female: 0, child: 0 }, 16000);
  try {
    const pose = throatPose(m, { deltaMm: 16, ratio: 3 }, "u")!;
    expect(pose.shape).toEqual({ larynxHeight: 0.8, pharynxWidth: 1.3 });
    expect(pose.mm).toBeCloseTo(8);
    expect(pose.ratio).toBeLessThan(2);
    expect(throatPose(m, REFERENCES[0], "x")).toBeUndefined();
  } finally {
    m.dispose();
  }
});
