import type { EngineExports } from "../wasm/wire.ts";

export const TELEMETRY_BLOCKS = 6;

/** One simultaneous snapshot at each block boundary. No render splitting,
 * phase prediction or history in the solver. postMessage clones the packet. */
export class FoldMotion {
  private view?: Float64Array;
  private readonly points = new Float32Array(4 * TELEMETRY_BLOCKS);
  private count = 0;

  reset() {
    this.count = 0;
  }

  sample(x: EngineExports, h: number) {
    const p = x.engine_tissue_motion(h);
    const mem = x.memory.buffer;
    if (this.view?.buffer !== mem || this.view.byteOffset !== p) this.view = new Float64Array(mem, p, 12);
    const s = this.view, a = this.points, i = this.count;
    // Means and half-differences in cm. Positive opens either side.
    a[i] = 10 * (s[0] + s[8]);
    a[i + 1] = 10 * (s[0] - s[8]);
    a[i + 2] = 10 * (s[1] + s[9]);
    a[i + 3] = 10 * (s[1] - s[9]);
    this.count += 4;
  }

  /** Drop the partial packet on attachment, resume or change of body. */
  packet(): Float32Array | undefined {
    const full = this.count === this.points.length;
    this.reset();
    return full ? this.points : undefined;
  }
}
