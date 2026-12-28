import { expect, test } from "bun:test";
import { FoldMotion, TELEMETRY_BLOCKS } from "../src/worklet/foldMotion.ts";
import type { EngineExports } from "../src/wasm/wire.ts";
import type { FromWorklet, ToWorklet } from "../src/worklet/protocol.ts";
import { wasmModule } from "./harness.ts";

test("the live fold scope pairs L/R in millimetres, never velocities or a previous body's samples", () => {
  const memory = new WebAssembly.Memory({ initial: 1 });
  let address = 64;
  const x = { memory, engine_tissue_motion: () => address } as unknown as EngineExports;
  const scope = new FoldMotion();
  function sample(lower: number, offset: number) {
    const raw = new Float64Array(memory.buffer, address, 12);
    raw.fill(99);
    raw[0] = lower;
    raw[1] = -lower;
    raw[8] = offset;
    raw[9] = -offset;
    scope.sample(x, 0);
  }
  sample(1, 2);
  expect(scope.packet()).toBeUndefined();
  sample(2, 3);
  scope.reset();
  for (let i = 0; i < TELEMETRY_BLOCKS; i++) {
    if (i === 1) memory.grow(1);
    if (i === 3) address = 512;
    sample(i * 0.01, 0.005);
  }
  const packet = scope.packet()!;
  expect(packet.length).toBe(24);
  const sent = structuredClone(packet);
  for (let i = 0; i < TELEMETRY_BLOCKS; i++) {
    const l = 0.1 * i + 0.05, r = 0.1 * i - 0.05;
    expect(packet.slice(4 * i, 4 * i + 4)).toEqual(new Float32Array([l, r, -l, -r]));
    sample(0.025, 0);
  }
  expect(scope.packet()).toBe(packet);
  expect(packet.slice(0, 4)).toEqual(new Float32Array([0.25, 0.25, -0.25, -0.25]));
  expect(packet).not.toEqual(sent);
  expect(scope.packet()).toBeUndefined();
});

test("switching the Balance and Ribs displays during a note leaves every PCM sample alone", async () => {
  type Port = { onmessage: (e: { data: ToWorklet }) => void };
  type Proc = { port: Port; process: (i: unknown, o: Float32Array[][]) => boolean };
  let Ctor: new (options: unknown) => Proc;
  const messages: FromWorklet[] = [];
  const g = globalThis as Record<string, unknown>;
  const previous = new Map(["sampleRate", "registerProcessor", "AudioWorkletProcessor"].map(k => [k, Object.getOwnPropertyDescriptor(g, k)]));
  try {
    g.sampleRate = 48000;
    g.AudioWorkletProcessor = class {
      port = { postMessage: (m: FromWorklet) => messages.push(structuredClone(m)) };
    };
    g.registerProcessor = (_: string, ctor: typeof Ctor) => { Ctor = ctor; };
    // @ts-expect-error the query gives this test its own worklet registration
    await import("../src/worklet/processor.ts?fold-motion");
    function play(display: boolean) {
      messages.length = 0;
      const voice = new Ctor({ processorOptions: { module: wasmModule } });
      const send = (data: ToWorklet) => voice.port.onmessage({ data });
      send({ type: "source", values: { f0: 155, pressure: 9, tissue: 1, foldAsymmetry: 0.08, natural: 1, lungs: 1, abdomen: 0.47 } });
      send({ type: "gate", level: 1 });
      const pcm = new Float32Array(128 * 96);
      for (let i = 0; i < 96; i++) {
        if (display && (i === 8 || i === 80)) send({ type: "foldScope", enabled: i === 8 });
        if (display && (i === 18 || i === 60)) send({ type: "breathScope", enabled: i === 18 });
        voice.process([], [[pcm.subarray(128 * i, 128 * (i + 1))]]);
      }
      expect(messages.some(m => m.type === "error")).toBe(false);
      const packets = messages.filter(m => m.type === "telemetry");
      expect(packets.length).toBe(16);
      const data = packets.map(m => m.foldMotion);
      for (const [i, packet] of packets.entries()) {
        const b = packet.breathMotion;
        expect(!!b).toBe(display && i >= 3 && i < 10);
        if (b) {
          expect(b.length).toBe(4);
          expect(b[0] + b[1]).toBeCloseTo(packet.t.lungVolume - 0.35, 6);
          expect(b[2]).toBe(0);
        }
      }
      if (display) {
        expect(data.map(Boolean)).toEqual(data.map((_, i) => i >= 2 && i < 13));
        expect(data[12]!.some((d, i, a) => i % 2 === 1 && Math.abs(d - a[i - 1]) > 0.01)).toBe(true);
      } else expect(data.some(Boolean)).toBe(false);
      return pcm;
    }
    const control = play(false);
    expect(control.some(x => Math.abs(x) > 0.001)).toBe(true);
    expect(play(true)).toEqual(control);
  } finally {
    for (const [k, value] of previous) {
      if (value) Object.defineProperty(g, k, value);
      else delete g[k];
    }
  }
});
