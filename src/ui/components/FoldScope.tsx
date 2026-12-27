import { useEffect, useRef } from "react";
import { engine } from "../../audio/AudioEngine.ts";
import { TEXT, V } from "../colors.ts";
import { label } from "../render/vector.ts";
import { useCanvasLoop } from "../useCanvas.ts";

const hint = "Outward displacement in the model. Left fold on X, right on Y. Equal motion lies on the diagonal.";
const historySeconds = 0.32;

/** Simultaneous positions, never a time waveform. A block can span
 * more than a cycle, so connecting these dots would invent motion. */
export function FoldScope() {
  const history = useRef<{ time: number; samples: Float32Array }[]>([]);
  useEffect(() => engine.onFoldMotion(({ t, foldMotion }) => {
    const rows = history.current;
    if (!foldMotion || (rows.length && rows[rows.length - 1].time >= t.clock)) rows.length = 0;
    if (!foldMotion) return;
    rows.push({ time: t.clock, samples: foldMotion });
    while (rows.length > 32 || rows[0].time < t.clock - historySeconds) rows.shift();
  }), []);

  const ref = useCanvasLoop(({ ctx, w, h }) => {
    const rows = history.current;
    let peak = 0;
    for (const { samples } of rows) for (const d of samples) peak = Math.max(peak, Math.abs(d));
    // Both plots and both axes always have the same scale.
    const extent = Math.max(0.25, Math.ceil(peak * 4) / 4);
    const r = Math.min((h - 52) / 2, w / 4 - 5);
    // Clear in backing pixels. Rounded scale × fractional CSS width can
    // otherwise fall just short of the last column on a narrow screen.
    ctx.save();
    ctx.resetTransform();
    ctx.clearRect(0, 0, ctx.canvas.width, ctx.canvas.height);
    ctx.restore();
    if (r < 12) return;
    const cy = (h - 16) / 2;
    const spacing = Math.min(w / 4, r + 18);
    const draw = (edge: number, name: string, color: string) => {
      const cx = w / 2 + (edge - 1) * spacing;
      label(ctx, name, cx, 11, { align: "center", color });
      ctx.strokeStyle = V.blueDim;
      ctx.lineWidth = 0.8;
      ctx.strokeRect(cx - r, cy - r, 2 * r, 2 * r);
      ctx.beginPath();
      ctx.moveTo(cx, cy - r);
      ctx.lineTo(cx, cy + r);
      ctx.moveTo(cx - r, cy);
      ctx.lineTo(cx + r, cy);
      ctx.moveTo(cx - r, cy + r);
      ctx.lineTo(cx + r, cy - r);
      ctx.stroke();
      ctx.fillStyle = color;
      for (let i = 0; i < rows.length; i++) {
        const { samples } = rows[i];
        ctx.globalAlpha = 0.24 + 0.76 * (i + 1) / rows.length;
        for (let j = edge; j < samples.length; j += 4) {
          const x = cx + samples[j] * r / extent;
          const y = cy - samples[j + 1] * r / extent;
          ctx.fillRect(x - 1, y - 1, 2, 2);
        }
      }
      ctx.globalAlpha = 1;
    };
    draw(0, "LOWER", V.amber);
    draw(2, "UPPER", V.white);
    label(ctx, w < 120 ? "X L   Y R" : "X LEFT   Y RIGHT", w / 2, h - 17, { color: TEXT.label, align: "center" });
    label(ctx, rows.length ? `±${extent.toFixed(2)} mm` : "HOLD A KEY", w / 2, h - 3, { color: TEXT.secondary, align: "center" });
  });
  return <canvas className="fold-scope" ref={ref} role="img" aria-label={hint} title={hint} />;
}
