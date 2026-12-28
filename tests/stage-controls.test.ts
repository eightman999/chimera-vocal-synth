import { expect, test } from "bun:test";
import { BODY_DIALS, MIC_DIALS, micAt, stageReset } from "../src/ui/stage.ts";
import { DEFAULT_STAGE, patchStage, STAGE_KEYS, STAGE_LIMITS } from "../src/wasm/stage.ts";

test("the Stage controls cover the complete engine record in wire order", () => {
  expect([...BODY_DIALS.map(d => d[0]), "mic", ...MIC_DIALS.map(d => d[0])]).toEqual([...STAGE_KEYS]);
  expect(STAGE_KEYS.map(key => DEFAULT_STAGE[key])).toEqual([
    1, 0, 0, 0, 0, 0, 0.5, 0.5, 0, 1, 0.5, false, 0, 0.5, 0, 0.17,
  ]);
});

test("the map has its origin at the mouth, front up, right positive, 34 units per metre", () => {
  expect(micAt(0.5, 0.5)).toEqual({ micX: 0, micY: 0 });
  expect(micAt(162 / 256, 94 / 256)).toEqual({ micX: 1, micY: 1 });
  expect(micAt(111 / 256, 145 / 256)).toEqual({ micX: -0.5, micY: -0.5 });
  // A captured pointer continues to move outside the map.
  expect(patchStage(DEFAULT_STAGE, micAt(-1, 2))).toMatchObject({ micX: -3, micY: -3, mic: false });
});

test("out-of-range edits stop at each limit and transient empty inputs keep the last position", () => {
  for (const key of STAGE_KEYS) {
    if (key === "mic") continue;
    const [lo, hi] = STAGE_LIMITS[key];
    const high = patchStage(DEFAULT_STAGE, { [key]: 1000 });
    expect(high[key]).toBe(hi);
    expect(patchStage(high, { [key]: NaN })).toEqual(high);
    expect(patchStage(high, { [key]: -1000 })[key]).toBe(lo);
  }
});

test("each reset preserves the other bank and leaves the defaults untouched", () => {
  const mic = { mic: true, micX: 0.4, micY: -0.2, micZ: 0.3, micWidth: 0 };
  const body = { neck: 15, knees: 20, brace: 0.2, motion: 0 };
  const both = patchStage(DEFAULT_STAGE, { ...mic, ...body });
  expect(patchStage(both, stageReset(true))).toEqual({ ...DEFAULT_STAGE, ...mic });
  expect(patchStage(both, stageReset(false))).toEqual({ ...DEFAULT_STAGE, ...body });
  expect(DEFAULT_STAGE).toMatchObject({ motion: 1, mic: false, micWidth: 0.17 });
});
