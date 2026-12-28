/**
 * Ownership and ordering of live control: the worklet applies messages in the order they arrive,
 * to the voice they were meant for (score messages right after a body change play on the new
 * voice; a beat stop cancels a hit sent just before it; a plan longer than the record area arrives
 * whole, a piece a render quantum, not cut at it), and MIDI notes held on several
 * keyboards/channels end only when the last one lets go. (Tagged releases: crates/chimera/tests/live_control.rs.)
 */
import { afterAll, beforeAll, describe, expect, test } from "bun:test";
import { wasmModule } from "./harness.ts";
import { decodeTelemetry, type TelemetryScratch } from "../src/worklet/telemetry.ts";
import type { FromWorklet } from "../src/worklet/protocol.ts";
import { fromUtf8, type EngineExports } from "../src/wasm/wire.ts";

describe("worklet ordering", () => {
  type Processor = {
    posted: FromWorklet[];
    port: { onmessage: (e: { data: unknown }) => void };
    process: (i: unknown, o: Float32Array[][]) => boolean;
    x: EngineExports;
    h: number;
    rest: unknown;
  };
  let Processor: new (o: unknown) => Processor;
  const g = globalThis as Record<string, unknown>;
  const saved = ["sampleRate", "AudioWorkletProcessor", "registerProcessor"].map((k) => [k, Object.getOwnPropertyDescriptor(g, k)] as const);
  beforeAll(async () => {
    g.sampleRate = 48000;
    g.AudioWorkletProcessor = class {
      posted: FromWorklet[] = [];
      port = { onmessage: null, postMessage: (m: FromWorklet) => this.posted.push(structuredClone(m)) };
    };
    g.registerProcessor = (_name: string, ctor: typeof Processor) => (Processor = ctor);
    await import("../src/worklet/processor.ts");
  });
  afterAll(() => {
    for (const [k, d] of saved) {
      if (d) Object.defineProperty(g, k, d);
      else delete g[k];
    }
  });

  function worklet() {
    const p = new Processor({ processorOptions: { module: wasmModule } });
    return { p, posted: p.posted, send: (data: unknown) => p.port.onmessage({ data }) };
  }

  test("a note scheduled right after a body change plays on the new voice; a stop cancels what came before it; a plan longer than the record area goes in whole, a piece a render quantum", () => {
    const { p, posted, send } = worklet();
    const block = () => p.process([], [[new Float32Array(128)]]);
    const { x, h } = p;
    const score = (): { t0: number }[] => {
      x.engine_score_json(h);
      return JSON.parse(fromUtf8(new Uint8Array(x.memory.buffer, x.chimera_result_ptr(), x.chimera_result_len())));
    };
    const scoreSize = () => score().length;
    const body = () => ({ female: x.engine_body_female(h), child: x.engine_body_child(h) });
    const FEMALE = { female: 1, child: 0 }, MALE = { female: 0, child: 0 }, CHILD = { female: 0, child: 1 };

    const breath = { t0: 0, t1: 1, rampIn: 0.04, rampOut: 0.05, strength: 1, targets: { breath: 1 }, label: "breath" };
    send({ type: "body", body: FEMALE });
    send({ type: "schedule", gestures: [breath], segments: [], end: 1, id: 1, replace: false, lead: 0.006 });
    block();
    expect(body()).toEqual(FEMALE); // the new voice
    expect(posted.filter((m) => m.type === "ready").at(-1)?.body).toEqual(FEMALE);
    expect(scoreSize()).toBe(1); // holding the note

    // a beat stop sent after a hit, around a body change, still cancels that hit
    send({ type: "beat", steps: [{ id: "B" }, null, null, null], bpm: 96, playing: true });
    for (let i = 0; i < 20; i++) block();
    send({ type: "body", body: MALE });
    send({ type: "beatHit", id: "B" });
    send({ type: "beat", playing: false });
    block();
    expect(body()).toEqual(MALE);
    expect(scoreSize()).toBe(0);

    // three full-size schedules, then a stop: the stop comes after all three
    const big = Array.from({ length: 4000 }, (_, i) => ({ ...breath, t0: 1 + i * 1e-3, t1: 1.5 + i * 1e-3, label: `g${i}` }));
    send({ type: "body", body: CHILD });
    for (let k = 0; k < 3; k++) send({ type: "schedule", gestures: big, segments: [], end: 1, id: 10 + k, replace: false });
    expect(scoreSize()).toBe(12000);
    send({ type: "stopSpeech" });
    block();
    expect(scoreSize()).toBe(0);

    // one plan longer than the record area (a long text in Speak) goes in whole: a record area's
    // worth with the message, then a piece a render quantum, none in the message's (review of #239:
    // a message encoding a whole score was 4.6 ms, past a quantum), all on the same clock and in
    // before the plan starts. Only the first piece replaces what was there; an empty plan still
    // clears it
    const long = Array.from({ length: 10000 }, (_, i) => ({ ...breath, t0: 1 + i * 1e-3, t1: 1.5 + i * 1e-3, label: `l${i}` }));
    const rest = () => p.rest;
    const sizes = (n = 4) => [scoreSize(), ...Array.from({ length: n }, () => (block(), scoreSize()))];
    send({ type: "schedule", gestures: [breath], segments: [], end: 1, id: 20, replace: false });
    send({ type: "schedule", gestures: long, segments: [], end: 11, id: 21, replace: true });
    expect(sizes()).toEqual([4000, 4000, 8000, 10000, 10000]);
    const held = score();
    expect(held.every((g, i) => Math.abs(g.t0 - held[0].t0 - i * 1e-3) < 1e-9)).toBe(true);
    expect(x.engine_clock(h)).toBeLessThan(held[0].t0 - 1); // in before the plan's time 0
    send({ type: "schedule", gestures: [], segments: [], end: 0, id: 22, replace: true });
    expect(scoreSize()).toBe(0);
    // a plan far past the score's room stops at it, and nothing is left to send
    const huge = Array.from({ length: 5 * 16384 }, (_, i) => ({ ...breath, t0: 1 + i * 1e-3, t1: 1.5 + i * 1e-3 }));
    send({ type: "schedule", gestures: huge, segments: [], end: 90, id: 23, replace: true });
    expect([...sizes(5), rest()]).toEqual([4000, 4000, 8000, 12000, 16000, 16384, null]);

    // whatever empties the score drops the rest of a long plan (a body change: the new voice starts
    // empty, its clock at zero); a live note (a plan that adds) keeps it
    const beat = { type: "beat", steps: [{ id: "B" }, null, null, null], bpm: 96, playing: true };
    for (const [what, before, then, size] of [
      ["stop", [], { type: "stopSpeech" }, 0],
      ["replace", [], { type: "schedule", gestures: [breath], segments: [], end: 1, id: 31, replace: true }, 1],
      ["body", [], { type: "body", body: MALE }, 0],
      ["beat stop", [beat], { type: "beat", playing: false }, 0],
      ["live note", [], { type: "schedule", gestures: [breath], segments: [], end: 1, id: 32, replace: false, lead: 0.006 }, 10001],
    ] as const) {
      for (const m of before) send(m);
      send({ type: "schedule", gestures: long, segments: [], end: 11, id: 30, replace: true });
      send(then);
      expect([what, sizes().at(-1), rest()]).toEqual([what, size, null]);
    }
    // a vibrato change while the rest is still to come reaches it too
    send({ type: "schedule", gestures: long.map((g) => ({ ...g, targets: { breath: 1, vibrato: 20 } })), segments: [], end: 11, id: 33, replace: true });
    send({ type: "sungVibrato", cents: 80 });
    sizes();
    expect(new Set((score() as unknown as { targets: { vibrato: number } }[]).map((g) => g.targets.vibrato))).toEqual(new Set([80]));
    expect(posted.filter((m) => m.type === "error")).toEqual([]);
  });

  test("output follows the quantum and wasm memory; posted snapshots outlive their layout", () => {
    const { p, posted, send } = worklet();
    const render = (n: number) => {
      const left = new Float32Array(n).fill(NaN), right = new Float32Array(n);
      p.process([], [[left, right]]);
      expect(left.every(Number.isFinite)).toBe(true);
      expect(left).toEqual(right);
    };
    send({ type: "gate", level: 1 });
    for (let i = 0; i < 12; i++) render(128);
    const first = posted.at(-1)!;
    if (first.type !== "telemetry") throw new Error("missing snapshot");
    const before = structuredClone(first);
    p.x.memory.grow(1);
    for (const n of [128, 64, 257, 128, 128, 128]) render(n);
    send({ type: "body", body: { female: 0, child: 1 } });
    for (let i = 0; i < 6; i++) render(128);
    expect(posted.filter((m) => m.type === "error")).toEqual([]);
    expect(posted.filter((m) => m.type === "telemetry")).toHaveLength(4);
    const last = posted.at(-1)!;
    if (last.type !== "telemetry") throw new Error("missing snapshot");
    expect(last.t.phAreas).toHaveLength(last.nPh);
    expect(last.nPh).not.toBe(first.nPh);
    expect(first).toEqual(before);
  });
});

test("telemetry scratch tracks channel offsets; the default decoder keeps snapshots independent", () => {
  const block = new Float64Array(40), labels = new Uint8Array(100);
  const scratch: TelemetryScratch = [];
  const read = () => decodeTelemetry(block, labels);
  block.set([2, 1, 2, 2, 0], 11);
  for (let i = 17; i < block.length; i++) block[i] = i + 0.3;
  const saved = read(), before = structuredClone(saved);
  expect(decodeTelemetry(block, labels, scratch)).toEqual(saved);
  block.set([2, 2, 1, 2, 0], 11); // same total, different pharynx and mouth
  block[17] = -1;
  expect(decodeTelemetry(block, labels, scratch)).toEqual(read());
  expect(saved).toEqual(before);
});

describe("MIDI ownership", () => {
  type Listener = ((e: { data: Uint8Array }) => void) | null;
  function fakeMidi() {
    const inputs = new Map<string, { id: string; name: string; state: string; onmidimessage: Listener }>();
    const access = { inputs, onstatechange: null as null | (() => void) };
    let resolve!: (a: typeof access) => void;
    let requests = 0;
    Object.defineProperty(globalThis.navigator, "requestMIDIAccess", {
      configurable: true,
      value: () => {
        requests++;
        return new Promise((r) => (resolve = r));
      },
    });
    const plug = (id: string) => inputs.set(id, { id, name: id, state: "connected", onmidimessage: null });
    const msg = (id: string, ...bytes: number[]) => inputs.get(id)!.onmidimessage?.({ data: Uint8Array.from(bytes) });
    return { access, plug, msg, grant: () => resolve(access), requests: () => requests };
  }

  test("one note per pitch across keyboards and channels; unplugging releases; disconnect cancels a pending request", async () => {
    const midi = await import("../src/ui/midi.ts");
    const f = fakeMidi();
    f.plug("A");
    f.plug("B");
    const log: string[] = [];
    let names: string[] = [];
    const h = { noteOn: (n: number) => log.push(`on ${n}`), noteOff: (n: number) => log.push(`off ${n}`), inputs: (x: string[]) => (names = x) };
    const c = midi.connectMidi(h);
    void midi.connectMidi(h); // a second click while the browser is asking
    expect(f.requests()).toBe(1);
    f.grant();
    await c;
    expect(names).toEqual(["A", "B"]);
    f.msg("A", 0x90, 60, 100); // A holds C4
    f.msg("B", 0x90, 60, 90); // B holds C4 too
    f.msg("A", 0x91, 60, 80); // and A again, on channel 2
    f.msg("A", 0x80, 60, 0);
    f.msg("A", 0x91, 60, 0); // note-on with velocity 0 = note-off
    expect(log).toEqual(["on 60"]); // B still holds it
    f.msg("B", 0x90, 64, 70);
    f.access.inputs.delete("B"); // B unplugged
    f.access.onstatechange!();
    expect(log).toEqual(["on 60", "on 64", "off 60", "off 64"]);
    midi.disconnectMidi();

    // disconnect while the browser is still asking: the late grant must not connect
    const g2 = fakeMidi();
    g2.plug("C");
    let late: string[] | null = null;
    const pending = midi.connectMidi({ ...h, inputs: (x) => (late = x) });
    midi.disconnectMidi();
    g2.grant();
    await pending;
    expect(late).toBeNull();
    expect(g2.access.inputs.get("C")!.onmidimessage).toBeNull();
  });
});
