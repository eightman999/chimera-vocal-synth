import { useEffect, useRef } from "react";
import { engine } from "../../audio/AudioEngine.ts";
import { TEXT, V } from "../colors.ts";
import { label, labelWidth } from "../render/vector.ts";
import { useCanvasLoop } from "../useCanvas.ts";

const hint = "Rib cage and abdomen over 3 seconds, as a percentage of vital capacity above or below relaxed expiration. Check shows inspiratory pressure on a downward leap.";
const seconds = 3;

/** Two contributions to the same change of volume. Keep a shared zero
 * and scale so that opposing movements remain visible during a note. */
export function BreathScope() {
  const history = useRef<{ time: number; wall: Float32Array }[]>([]);
  useEffect(() => engine.onBreathMotion(({ t, breathMotion: wall }) => {
    const rows = history.current;
    const last = rows.at(-1);
    if (last && (last.time >= t.clock || t.clock - last.time > 0.15)) rows.length = 0;
    if (!wall || wall.every(x => x === 0)) {
      rows.length = 0;
      return;
    }
    rows.push({ time: t.clock, wall });
    while (rows[0].time < t.clock - seconds || rows.length > 800) rows.shift();
  }), []);

  const ref = useCanvasLoop(({ ctx, w, h }) => {
    ctx.save();
    ctx.resetTransform();
    ctx.clearRect(0, 0, ctx.canvas.width, ctx.canvas.height);
    ctx.restore();
    if (w < 50 || h < 60) return;
    const rows = history.current;
    const last = rows.at(-1);
    const top = 18, bottom = h - 22, left = 2, width = w - 4;
    const y = (v: number) => top + (bottom - top) * (0.62 - v);
    ctx.strokeStyle = V.blueDim;
    ctx.lineWidth = 0.8;
    ctx.strokeRect(left, top, width, bottom - top);
    ctx.beginPath();
    for (const v of [0.4, 0.2, 0, -0.2]) {
      ctx.moveTo(left, y(v));
      ctx.lineTo(w - left, y(v));
    }
    for (const x of [left + width / 3, left + 2 * width / 3]) {
      ctx.moveTo(x, top);
      ctx.lineTo(x, bottom);
    }
    ctx.stroke();
    const draw = (i: number, name: string, color: string) => {
      const title = last ? name + " " + Math.round(100 * last.wall[i]) + "%" : name;
      label(ctx, labelWidth(ctx, title) < width / 2 - 2 ? title : name, i ? w - left : left, 11,
        { color, align: i ? "right" : "left", moving: true });
      if (!last) return;
      ctx.strokeStyle = ctx.fillStyle = color;
      ctx.lineWidth = 1.5;
      ctx.beginPath();
      for (const row of rows) {
        ctx.lineTo(w - left - (last.time - row.time) * width / seconds, y(row.wall[i]));
      }
      ctx.stroke();
      ctx.fillRect(w - 5, y(last.wall[i]) - 1.5, 4, 3);
    };
    draw(0, "RIBS", V.amber);
    draw(1, w > 173 ? "ABDOMEN" : "ABD", V.white);
    const caption = last ? "CHECK " + last.wall[2].toFixed(2) + " cmH₂O" : "LUNGS + NATURAL";
    label(ctx, caption, w / 2, h - 4, { color: TEXT.label, align: "center", moving: true });
  });
  return <canvas className="fold-scope" ref={ref} role="img" aria-label={hint} title={hint} />;
}
