/**
 * The wasm build of the Rust engine: no imports, and the same samples as the native build (bit
 * for bit) on the voice scenarios, driven through the gesture-record codec the worklet uses.
 * Needs `bun run wasm` (the wasm build) and cargo (it renders the native reference).
 */
import { fileURLToPath } from "node:url";
import { describe, expect, test } from "bun:test";
import { readFileSync, existsSync } from "node:fs";
import { writeGestures, writeSteps, scheduleRecords, CONTROL_KEYS, SOURCE_KEYS, VALUE_SLOTS, LAYOUT_VERSION, GESTURE_RECORD, MAX_BEAT_STEPS } from "../src/wasm/wire.ts";
import type { BodyMix, Gesture } from "../src/wasm/types.ts";

const ROOT = fileURLToPath(new URL("..", import.meta.url));
const WASM = `${ROOT}target/wasm32-unknown-unknown/release/chimera_wasm.wasm`;

interface Exports {
  memory: WebAssembly.Memory;
  [k: string]: unknown;
}

function instance(): Exports {
  const mod = new WebAssembly.Module(readFileSync(WASM));
  expect(WebAssembly.Module.imports(mod)).toEqual([]);
  return new WebAssembly.Instance(mod, {}).exports as unknown as Exports;
}

type Op = { at: number; op: string; [k: string]: unknown };
type F = (...a: number[]) => number;

function render(x: Exports, s: { body: string | BodyMix; fsOut: number; samples: number; ops: Op[] }): Float32Array {
  const fn = (name: string) => x[name] as F;
  const h = fn("engine_new")(s.fsOut);
  if (typeof s.body === "string") {
    const [female, child] = { male: [0, 0], female: [1, 0], child: [0, 1] }[s.body] ?? [0, 0];
    if (female || child) fn("engine_set_body")(h, female, child);
  } else {
    const b = s.body;
    fn("engine_set_body")(h, b.female, b.child, b.size ?? NaN, b.throat ?? NaN, b.folds ?? NaN, b.sinuses ?? NaN, b.low ?? NaN, b.high ?? NaN,
      b.thickness ?? NaN, b.tube ?? NaN, b.fossa ?? NaN, b.take ?? NaN);
  }
  const out = new Float32Array(s.samples);
  const ops = [...s.ops].sort((a, b) => a.at - b.at);
  let i = 0, oi = 0;
  while (i < s.samples) {
    while (oi < ops.length && ops[oi].at <= i) {
      const o = ops[oi++];
      const vals = () => new Float64Array(x.memory.buffer, fn("engine_values")(h), VALUE_SLOTS).fill(NaN);
      if (o.op === "gate") fn("engine_set_gate")(h, o.level as number);
      else if (o.op === "artic") {
        const v = vals();
        for (const [k, val] of Object.entries(o.values as object)) v[CONTROL_KEYS.indexOf(k as never)] = val as number;
        fn("engine_set_artic")(h, o.tipFree === undefined ? 2 : o.tipFree ? 1 : 0);
      } else if (o.op === "source") {
        const v = vals();
        for (const [k, val] of Object.entries(o.values as object)) v[SOURCE_KEYS.indexOf(k)] = typeof val === "boolean" ? (val ? 1 : 0) : val;
        fn("engine_set_source")(h);
      } else if (o.op === "schedule") {
        const gs = o.gestures as Gesture[];
        const n = writeGestures(x.memory.buffer, fn("engine_records")(h), gs, 4000);
        fn("engine_schedule")(h, n, o.offset as number, 0);
      } else if (o.op === "release") fn("engine_release")(h, o.tag as number);
      else fn("engine_stop_speech")(h);
    }
    const next = oi < ops.length ? Math.max(i + 1, ops[oi].at) : Infinity;
    const m = Math.min(128, s.samples - i, next - i);
    const p = fn("engine_render")(h, m);
    out.set(new Float32Array(x.memory.buffer, p, m), i);
    i += m;
  }
  fn("engine_free")(h);
  return out;
}

describe("wasm engine", () => {
  test.skipIf(!existsSync(WASM))("natural reaches the folds through the worklet source slots", () => {
    const x = instance();
    expect((x.chimera_layout_version as F)()).toBe(LAYOUT_VERSION);
    expect((x.chimera_gesture_record_size as F)()).toBe(GESTURE_RECORD);
    const sing = (natural?: number) => render(x, {
      body: "female", samples: 16384, fsOut: 48000,
      ops: [{ at: 0, op: "source", values: { f0: 330, ...(natural === undefined ? {} : { natural }) } }, { at: 0, op: "gate", level: 1 }],
    });
    const original = sing(), coupled = sing(1);
    expect(original).toEqual(sing(0));
    expect(coupled.every(Number.isFinite)).toBe(true);
    expect(coupled.some((s, i) => Math.abs(s - original[i]) > 0.01)).toBe(true);
    expect(coupled).toEqual(sing(1));
  });
  // cheeks, falsetto and growl came with layout 7, the build with engine_set_body's last four arguments
  test.skipIf(!existsSync(WASM))("the voice's colours and the build reach the engine", () => {
    const x = instance();
    const held = (values: Record<string, number>) => render(x, { body: "male", samples: 16384, fsOut: 48000, ops: [{ at: 0, op: "source", values: { f0: 150, natural: 1, ...values } }, { at: 0, op: "gate", level: 1 }] });
    const plain = held({});
    for (const k of ["cheeks", "falsetto", "growl"]) {
      const v = held({ [k]: 1 });
      expect(v.every(Number.isFinite)).toBe(true);
      expect(`${k} ${v.some((s, i) => Math.abs(s - plain[i]) > 0.005)}`).toBe(`${k} true`);
      expect(held({ [k]: 0 })).toEqual(plain);
    }
    // strain, raw and inhale came with layout 8, and the range with engine_set_body's last two arguments
    expect(held({ raw: 1 }).some((s, i) => Math.abs(s - plain[i]) > 0.005)).toBe(true);
    const strained = (low: number, high: number) => {
      const h = (x.engine_new as F)(48000);
      (x.engine_set_body as F)(h, 0, 0, 1, 1, 1, 0, low, high);
      const v = new Float64Array(x.memory.buffer, (x.engine_values as F)(h), VALUE_SLOTS).fill(NaN);
      v[SOURCE_KEYS.indexOf("f0")] = 330;
      v[SOURCE_KEYS.indexOf("strain")] = 1;
      (x.engine_set_source as F)(h);
      (x.engine_set_gate as F)(h, 1);
      const out: number[] = [];
      for (let k = 0; k < 128; k++) out.push(...new Float32Array(x.memory.buffer, (x.engine_render as F)(h, 128), 128));
      (x.engine_free as F)(h);
      return out;
    };
    const inside = strained(40, 70), over = strained(40, 52);
    expect(over.some((s, i) => Math.abs(s - inside[i]) > 0.005)).toBe(true);
    const h = (x.engine_new as F)(48000);
    const sections = () => (x.engine_telemetry as F)(h) && (x.engine_n_ph as F)(h) + (x.engine_n_or as F)(h);
    (x.engine_set_body as F)(h, 0, 0, 0.8, 0.8, 1, 0);
    const small = sections();
    (x.engine_set_body as F)(h, 0, 0, 1.2, 1.25, 1, 0);
    expect(sections()).toBeGreaterThanOrEqual(small);
    (x.engine_free as F)(h);
  });
  test.skipIf(!existsSync(WASM))("individual anatomy, attack and mixed voice have independent worklet controls", () => {
    const x = instance();
    const s = JSON.parse(readFileSync(`${ROOT}crates/chimera-wasm/examples/voice_controls.json`, "utf8"));
    const plain = { female: 0, child: 0 };
    const sing = (body: BodyMix, source = {}) => render(x, {
      ...s, body, ops: [{ ...s.ops[0], values: { natural: 1, f0: 350, pressure: 9.5, ...source } }, ...s.ops.slice(1)],
    });
    const ref = sing(plain);
    expect(sing({ ...plain, thickness: 1, tube: 1, fossa: 1, take: 0 }, { onset: 0, chest: 0, tissue: 0 })).toEqual(ref);
    for (const [k, v] of Object.entries(s.body)) {
      if (!["thickness", "tube", "fossa", "take"].includes(k)) continue;
      const a = sing({ ...plain, [k]: v });
      expect(a.every(Number.isFinite)).toBe(true);
      expect(a.some((y, i) => Math.abs(y - ref[i]) > 0.001)).toBe(true);
    }
    for (const k of ["onset", "chest", "tissue"]) {
      const a = sing(plain, { [k]: 1 });
      expect(a.every(Number.isFinite)).toBe(true);
      expect(a.some((y) => Math.abs(y) > 0.001)).toBe(true);
      expect(a.some((y, i) => Math.abs(y - ref[i]) > 0.001)).toBe(true);
    }
  });
  test.skipIf(!existsSync(WASM))("height and lower pharynx width each reach the voice, with neutral defaults", () => {
    const x = instance();
    const held = (values: Record<string, number>) => render(x, {
      body: "male", fsOut: 48000, samples: 12288,
      ops: [
        { at: 0, op: "source", values: { f0: 150, natural: 1, tissue: 1, lungs: 1, abdomen: 0.14, ...values } },
        { at: 0, op: "gate", level: 1 },
      ],
    });
    const plain = held({});
    expect(held({ larynxHeight: 0, pharynxWidth: 1 })).toEqual(plain);
    for (const [key, value] of Object.entries({ larynxHeight: -0.4, pharynxWidth: 1.25 })) {
      const changed = held({ [key]: value });
      expect(changed.every(Number.isFinite)).toBe(true);
      expect(changed.some((s) => Math.abs(s) > 0.001)).toBe(true);
      expect(changed.some((s, i) => Math.abs(s - plain[i]) > 0.0001)).toBe(true);
    }
  });
  test.skipIf(!existsSync(WASM))("the width probe follows the moving tract, not the requested target", () => {
    const x = instance();
    const fn = (name: string) => x[name] as F;
    const h = fn("engine_new")(48000);
    try {
      const width = () => fn("engine_pharynx_width")(h);
      const values = new Float64Array(x.memory.buffer, fn("engine_values")(h), VALUE_SLOTS).fill(NaN);
      values[SOURCE_KEYS.indexOf("pharynxWidth")] = 1.25;
      fn("engine_set_source")(h);
      fn("engine_set_gate")(h, 1);
      expect(width()).toBe(1);
      fn("engine_render")(h, 256);
      const early = width();
      expect(early).toBeGreaterThan(1);
      expect(early).toBeLessThan(1.25);
      fn("engine_render")(h, 4096);
      expect(width()).toBeGreaterThan(early);
      expect(width()).toBeLessThanOrEqual(1.25);
    } finally {
      fn("engine_free")(h);
    }
  });
  test.skipIf(!existsSync(WASM))("the ventricular slit moves only with mechanical growl and releases on its own", () => {
    const x = instance();
    const fn = (name: string) => x[name] as F;
    const h = fn("engine_new")(48000);
    const area = () => fn("engine_ventricular_area")(h);
    const source = (tissue: number, growl: number) => {
      const v = new Float64Array(x.memory.buffer, fn("engine_values")(h), VALUE_SLOTS).fill(NaN);
      for (const [key, value] of Object.entries({ tissue, growl, f0: 150, natural: 1, pressure: 9 })) {
        v[SOURCE_KEYS.indexOf(key)] = value;
      }
      fn("engine_set_source")(h);
    };
    try {
      fn("engine_set_gate")(h, 1);
      source(0, 1);
      fn("engine_render")(h, 128);
      expect(area()).toBe(0);
      source(1, 1);
      const memory = x.memory.buffer.byteLength;
      let low = Infinity, high = 0;
      for (let i = 0; i < 240; i++) {
        fn("engine_render")(h, 128);
        if (i < 120) continue;
        const a = area();
        low = Math.min(low, a);
        high = Math.max(high, a);
      }
      expect(low).toBeGreaterThan(0);
      expect(high - low).toBeGreaterThan(0.01);
      expect(fn("engine_tissue_cycles")(h)).toBeGreaterThan(60);
      source(1, 0);
      fn("engine_render")(h, 128);
      expect(area()).toBeGreaterThan(0);
      for (let i = 0; i < 100; i++) fn("engine_render")(h, 128);
      expect(area()).toBe(0);
      expect(x.memory.buffer.byteLength).toBe(memory);
    } finally {
      fn("engine_free")(h);
    }
  });

  test.skipIf(!existsSync(WASM))("the mechanical probe observes both margins without disturbing the voice", () => {
    const x = instance();
    const fn = (name: string) => x[name] as F;
    const h = fn("engine_new")(48000);
    const source = (tissue: number, foldAsymmetry = 0) => {
      const v = new Float64Array(x.memory.buffer, fn("engine_values")(h), VALUE_SLOTS).fill(NaN);
      v[SOURCE_KEYS.indexOf("tissue")] = tissue;
      v[SOURCE_KEYS.indexOf("foldAsymmetry")] = foldAsymmetry;
      v[SOURCE_KEYS.indexOf("f0")] = 150;
      fn("engine_set_source")(h);
    };
    const probe = () => new Float64Array(x.memory.buffer, fn("engine_tissue_motion")(h), 12).slice();
    try {
      expect(probe()).toEqual(new Float64Array(12));
      source(1);
      fn("engine_set_gate")(h, 1);
      const out = new Float32Array(12288);
      const peaks = new Float64Array(12);
      let separation = 0;
      for (let i = 0; i < out.length; i += 6) {
        const ptr = fn("engine_render")(h, 6);
        out.set(new Float32Array(x.memory.buffer, ptr, 6), i);
        const m = probe();
        m.forEach((v, k) => { peaks[k] = Math.max(peaks[k], Math.abs(v)); });
        separation = Math.max(separation, Math.abs(m[0] - m[1]));
      }
      expect(peaks.slice(0, 8).every((v) => v > 0 && Number.isFinite(v))).toBe(true);
      expect(peaks.slice(8)).toEqual(new Float64Array(4));
      expect(separation).toBeGreaterThan(0.001);
      expect(fn("engine_tissue_steps")(h)).toBe(2 * out.length);
      expect(fn("engine_tissue_cycles")(h)).toBeGreaterThan(20);
      source(0);
      expect(probe()).toEqual(new Float64Array(12));
      fn("engine_render")(h, 128);
      expect(fn("engine_tissue_steps")(h)).toBe(2 * out.length);
      const ref = render(x, { body: "male", samples: out.length, fsOut: 48000, ops: [
        { at: 0, op: "source", values: { f0: 150, tissue: 1 } }, { at: 0, op: "gate", level: 1 },
      ] });
      expect(ref).toEqual(out);

      // Slots 8–11 are half the left/right difference in lower and upper displacement,
      // followed by the corresponding velocities. Excite the pair after switching back.
      source(1, 0.08);
      const differences = new Float64Array(4);
      for (let i = 0; i < 128; i++) {
        fn("engine_render")(h, 96);
        probe().slice(8).forEach((v, k) => { differences[k] = Math.max(differences[k], Math.abs(v)); });
      }
      expect(differences.every((v) => Number.isFinite(v) && v > 0)).toBe(true);
      source(0, 0.08);
      fn("engine_render")(h, 128);
      expect(probe()).toEqual(new Float64Array(12));
    } finally {
      fn("engine_free")(h);
    }
  });
  test.skipIf(!existsSync(WASM))("renders the voice scenarios bit-identically to the native build", () => {
    const proc = Bun.spawnSync(["cargo", "run", "-q", "--release", "-p", "chimera-wasm", "--example", "render_scenarios"], { cwd: ROOT });
    expect(proc.exitCode).toBe(0);
    const scenarios = JSON.parse(readFileSync(`${ROOT}crates/chimera/tests/golden/voice.json`, "utf8"));
    scenarios.push(JSON.parse(readFileSync(`${ROOT}crates/chimera-wasm/examples/voice_controls.json`, "utf8")));
    scenarios.push(JSON.parse(readFileSync(`${ROOT}crates/chimera-wasm/examples/tissue_controls.json`, "utf8")));
    const x = instance();
    for (const s of scenarios) {
      const wasm = render(x, s);
      const native = new Float32Array(readFileSync(`${ROOT}target/native-render/${s.name}.f32`).buffer.slice(0));
      expect(wasm.length).toBe(native.length);
      let diff = 0, first = -1, maxd = 0;
      for (let i = 0; i < wasm.length; i++)
        if (Object.is(wasm[i], native[i]) === false) {
          diff++;
          if (first < 0) first = i;
          maxd = Math.max(maxd, Math.abs(wasm[i] - native[i]));
        }
      if (diff) console.log(`${s.name}: first difference at ${first} (${(first / s.fsOut).toFixed(4)} s): wasm ${wasm[first]} native ${native[first]}; max |Δ| ${maxd}`);
      expect(`${s.name}: ${diff} samples differ`).toBe(`${s.name}: 0 samples differ`);
    }
  }, 120000);
  test("gesture records include a live vibrato scale after the label", () => {
    expect(GESTURE_RECORD).toBe(296);
    expect(CONTROL_KEYS.length).toBe(24);
  });

  // #100: the worklet's path for a long beat (writeSteps → engine_set_beat) played only the first
  // 128 steps, then looped, and the tempo stopped at 200 bpm
  test.skipIf(!existsSync(WASM))("a 256-step beat plays to its last step at 240 bpm", () => {
    const x = instance();
    const fn = (name: string) => x[name] as F;
    const fs = 16000;
    const h = fn("engine_new")(fs);
    const steps = Array.from({ length: 300 }, (_, i) => ({ id: ["B", "t", "Pf", "t"][i % 4] }));
    const n = writeSteps(x.memory.buffer, fn("engine_records")(h), steps);
    expect(n).toBe(MAX_BEAT_STEPS);
    fn("engine_set_beat")(h, 1, n, 240, 0, 1);
    let last = -1, top = -1, firstAt = -1, loopedAt = -1;
    for (let i = 0; i < 17 * fs && loopedAt < 0; i += 128) {
      fn("engine_render")(h, 128);
      const s = fn("engine_beat_step")(h);
      if (s === 0 && firstAt < 0) firstAt = i / fs;
      if (s >= 0 && s < last) loopedAt = i / fs;
      top = Math.max(top, s);
      last = s;
    }
    expect(top).toBe(MAX_BEAT_STEPS - 1);
    // 256 sixteenths at 240 bpm: 16 s
    expect(loopedAt - firstAt).toBeCloseTo(16, 1);
  });

  // review of #239: past the score's room a plan's gestures are only dropped, so encoding and sending
  // them was work for nothing on the audio thread, and it grew with the plan: 79,000 gestures took
  // 20 ms (the worklet sends these pieces a render quantum apart: tests/live-control.test.ts)
  test.skipIf(!existsSync(WASM))("a plan far past the score's room is sent a record area at a time, and stops at the room", () => {
    const x = instance();
    const fn = (name: string) => x[name] as F;
    const h = fn("engine_new")(48000);
    const room = () => fn("engine_score_room")(h);
    expect(room()).toBe(16384);
    // the exports, counting what reaches the engine
    let sent = 0, calls = 0, refused = 0;
    const counting = {
      ...x,
      engine_schedule: (h: number, n: number, lead: number, replace: number) => (calls++, (sent += n), fn("engine_schedule")(h, n, lead, replace)),
      engine_refuse: (h: number, n: number) => ((refused += n), fn("engine_refuse")(h, n)),
    } as unknown as Parameters<typeof scheduleRecords>[0];
    const plan: Gesture[] = Array.from({ length: 5 * 16384 }, (_, i) => ({ t0: 1 + i * 1e-3, t1: 1.5 + i * 1e-3, rampIn: 0.04, rampOut: 0.05, strength: 1, targets: { breath: 0.5 } }));
    // a score partly full takes the room left, a record area at a time, and counts the rest
    scheduleRecords(counting, h, plan.slice(0, 100), 0.03, false);
    sent = calls = 0;
    scheduleRecords(counting, h, plan, 0.03, false);
    expect([sent, calls, refused, room()]).toEqual([16384 - 100, 5, plan.length - (16384 - 100), 0]);
    // a replacing plan has the whole score
    sent = calls = refused = 0;
    scheduleRecords(counting, h, plan, 0.03, true);
    expect([sent, calls, refused, room()]).toEqual([16384, 5, plan.length - 16384, 0]);
    // a full score takes nothing more (one call, empty, as an empty plan makes)
    sent = calls = refused = 0;
    scheduleRecords(counting, h, plan.slice(0, 10), 0.03, false);
    expect([sent, calls, refused]).toEqual([0, 1, 10]);
    fn("engine_free")(h);
  });
});
