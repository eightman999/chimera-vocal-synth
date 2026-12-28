import { engine } from "../../audio/AudioEngine.ts";
import { TEXT, V } from "../colors.ts";
import { label } from "../render/vector.ts";
import { useCanvasLoop } from "../useCanvas.ts";

const hint = "Air passage from the vocal folds to the lips. Amber is the pharynx, white the mouth. The outline follows the radius of each section.";

/** Read the actual section areas after contact correction and rate limits.
 * Keep the scale fixed so that a wider pharynx cannot shrink the mouth. */
export function TractScope() {
  const ref = useCanvasLoop(({ ctx, w, h }) => {
    // Clear in backing pixels so rounding never leaves an edge of the last frame.
    ctx.save();
    ctx.resetTransform();
    ctx.clearRect(0, 0, ctx.canvas.width, ctx.canvas.height);
    ctx.restore();
    if (w < 45 || h < 60) return;
    const t = engine.latest?.t;
    const length = t ? t.phLen + t.orLen : 0;
    if (!t || !(length > 0)) {
      label(ctx, "TRACT", w / 2, h / 2, { color: TEXT.label, align: "center" });
      return;
    }
    const middle = h / 2;
    const sx = (w - 6) / Math.max(20, length);
    const left = (w - length * sx) / 2;
    const size = Math.min(h / 2 - 22, sx * 3);
    function tube(areas: Float32Array, start: number, len: number, color: string) {
      const step = len * sx / areas.length;
      ctx.beginPath();
      for (let i = 0; i < areas.length; i++) {
        const x = left + start * sx + step * i;
        const radius = size * Math.min(1, Math.sqrt(Math.max(0, areas[i]) / (Math.PI * 9)));
        for (const sign of [-1, 1]) {
          ctx.moveTo(x, middle + sign * radius);
          ctx.lineTo(x + step, middle + sign * radius);
        }
      }
      ctx.strokeStyle = color;
      ctx.lineWidth = 1.8;
      ctx.stroke();
    }
    tube(t.phAreas, 0, t.phLen, V.amber);
    tube(t.orAreas, t.phLen, t.orLen, V.white);
    label(ctx, (w < 114 ? "" : "TRACT ") + length.toFixed(1) + " cm", w / 2, 14, { color: TEXT.label, align: "center", moving: true });
    label(ctx, "FOLDS", 2, h - 4, { color: V.amber });
    label(ctx, "LIPS", w - 2, h - 4, { color: V.white, align: "right" });
  });
  return <canvas className="tract-scope" ref={ref} role="img" aria-label={hint} title={hint} />;
}
