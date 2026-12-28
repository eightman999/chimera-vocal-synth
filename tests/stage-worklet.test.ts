import { expect, test } from "bun:test";
import { DEFAULT_STAGE, type Stage } from "../src/wasm/stage.ts";
import type { FromWorklet, ToWorklet } from "../src/worklet/protocol.ts";
import { wasmModule } from "./harness.ts";

test("the actual worklet carries two delayed channels and the physical stage across a voice replacement", async () => {
  type Port = { onmessage: (e: { data: ToWorklet }) => void };
  type Proc = { port: Port; process: (i: unknown, o: Float32Array[][]) => boolean };
  let Ctor: new (options: unknown) => Proc;
  const reports: FromWorklet[] = [];
  const g = globalThis as Record<string, unknown>;
  const keys = ["sampleRate", "registerProcessor", "AudioWorkletProcessor"];
  const previous = new Map(keys.map(key => [key, Object.getOwnPropertyDescriptor(g, key)]));
  try {
    g.sampleRate = 48000;
    g.AudioWorkletProcessor = class {
      port = { postMessage: (m: FromWorklet) => reports.push(structuredClone(m)) };
    };
    g.registerProcessor = (_: string, c: typeof Ctor) => { Ctor = c; };
    // @ts-expect-error isolate the registration from the other worklet tests
    await import("../src/worklet/processor.ts?stage");
    function run(stage: Stage, display: boolean) {
      reports.length = 0;
      const p = new Ctor({ processorOptions: { module: wasmModule } });
      const send = (data: ToWorklet) => p.port.onmessage({ data });
      send({ type: "stage", values: stage });
      send({ type: "body", body: { female: 1, child: 0 } });
      send({ type: "source", values: { f0: 240, pressure: 8, tissue: 1, lungs: 1, natural: 1 } });
      send({ type: "gate", level: 1 });
      if (display) send({ type: "breathScope", enabled: true });
      const left = new Float32Array(128 * 110);
      const right = new Float32Array(left.length);
      for (let i = 0; i < left.length; i += 128) {
        p.process([], [[left.subarray(i, i + 128), right.subarray(i, i + 128)]]);
      }
      expect(reports.some(m => m.type === "error")).toBe(false);
      const snapshots = reports.filter(m => m.type === "telemetry");
      expect(snapshots.length).toBeGreaterThan(10);
      expect(snapshots.every(m => Boolean(m.stageMotion) === display)).toBe(true);
      if (display) {
        const final = snapshots.at(-1)!.stageMotion!;
        expect(final.length).toBe(8);
        expect(final.every(Number.isFinite)).toBe(true);
        expect(final[5]).toBeGreaterThan(0.04);
        expect(final[7]).toBeGreaterThan(1);
        expect(snapshots[0].stageMotion).not.toEqual(final);
      }
      expect(left.some(x => Math.abs(x) > 0.01)).toBe(true);
      return [left, right];
    }
    const position = { ...DEFAULT_STAGE, lean: 6, neck: 22, arms: 70, mic: true, micX: 0.4, micZ: 0.1 };
    const [a, b] = run(position, true);
    expect(a).not.toEqual(b);
    expect(run({ ...position, micX: -0.4 }, false)).toEqual([b, a]);
    const [dry, other] = run(DEFAULT_STAGE, false);
    expect(dry).toEqual(other);
    const [one, two] = run({ ...position, micWidth: 0 }, false);
    expect(one).toEqual(two);
    expect(one).not.toEqual(dry);
  } finally {
    for (const [key, descriptor] of previous) {
      if (descriptor) Object.defineProperty(g, key, descriptor);
      else delete g[key];
    }
  }
});
