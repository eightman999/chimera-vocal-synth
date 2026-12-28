/**
 * The human voice's flat telemetry block (`VoiceTelemetry::write_flat` in
 * crates/chimera/src/voice/human_voice.rs), as the UI reads it. Shared by the AudioWorklet and the
 * plugin bridge, so it must not use anything the AudioWorkletGlobalScope lacks.
 */
import { fromUtf8 } from "../wasm/wire.ts";
import type { VoiceTelemetry } from "../wasm/types.ts";

/** scalars at the head of the block: phLen … clock, the array lengths nArtic, nPh, nOr, nScope, nActive, then lungVolume */
export const TELE_HEADER = 17;
/** bytes of the active-label area: up to 4 × (length byte, 24 bytes) */
export const TELE_LABELS = 4 * 25;

/** The block's whole length, from its header. */
export function telemetryLength(head: Float64Array): number {
  const [nArtic, nPh, nOr, nScope] = [head[11], head[12], head[13], head[14]];
  return TELE_HEADER + nArtic + 3 * (nPh + nOr) + 2 * nScope;
}

export type TelemetryScratch = { src: Float64Array; dst: Float32Array }[];

/** By default each snapshot owns its arrays. With scratch, copy or post the
 * snapshot before the next decode. Neither mode exposes the wasm buffer. */
export function decodeTelemetry(block: Float64Array, labels: Uint8Array, scratch?: TelemetryScratch): { t: VoiceTelemetry; nPh: number; nOr: number } {
  const [phLen, orLen, velumPort, f0, voicing, pLung, outRms, noiseLevel, noiseNode, gate, clock, nArtic, nPh, nOr, nScope, nActive, lungVolume] = block;
  let o = TELE_HEADER, i = 0;
  const take = (n: number) => {
    const start = o;
    o += n;
    if (!scratch) return Float32Array.from(block.subarray(start, o));
    let pair = scratch[i];
    if (!pair || pair.src.buffer !== block.buffer || pair.src.byteOffset !== block.byteOffset + start * Float64Array.BYTES_PER_ELEMENT || pair.src.length !== n) {
      pair = scratch[i] = { src: block.subarray(start, o), dst: new Float32Array(n) };
    }
    i++;
    pair.dst.set(pair.src);
    return pair.dst;
  };
  const artic = take(nArtic), phAreas = take(nPh), orAreas = take(nOr), pressureRms = take(nPh + nOr), flow = take(nPh + nOr), glottalArea = take(nScope), glottalFlow = take(nScope);
  const active: string[] = [];
  for (let i = 0; i < nActive; i++) active.push(fromUtf8(labels.subarray(i * 25 + 1, i * 25 + 1 + labels[i * 25])));
  return { t: { artic, phAreas, orAreas, phLen, orLen, pressureRms, flow, velumPort, glottalArea, glottalFlow, f0, voicing, pLung, outRms, noiseLevel, noiseNode, gate, clock, lungVolume, active }, nPh, nOr };
}
