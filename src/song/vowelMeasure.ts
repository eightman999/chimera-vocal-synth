// Estimate periodicity on a low-passed copy near 16 kHz. Keep the original
// buffer (and its high formants) intact for the caller's spectrum analysis.
function downsample(pcm: Float32Array, rate: number, stride: number, x: Float64Array) {
  const high = 1 - Math.exp((-2 * Math.PI * 50) / rate);
  const low = 1 - Math.exp((-2 * Math.PI * 1600) / rate);
  let dc = 0, a = 0, b = 0, c = 0;
  for (let i = 0; i < pcm.length; i++) {
    const v = pcm[i];
    if (!Number.isFinite(v)) throw new Error("Invalid recording");
    dc += high * (v - dc);
    a += low * (v - dc - a);
    b += low * (a - b);
    c += low * (b - c);
    if (i % stride === 0) x[i / stride] = c;
  }
}

// Normalized autocorrelation in a 40 ms frame. Search above the voice
// range too, so an out-of-range tone isn't mistaken for a lower octave.
function pitch(x: Float64Array, start: number, end: number, rate: number) {
  const first = Math.floor(rate / 1300), last = Math.ceil(rate / 75);
  let period = 0, confidence = 0;
  let m = 0, r = 0;
  for (let lag = first - 1; lag <= last + 1; lag++) {
    let cross = 0, power = 0;
    for (let i = start; i < end - lag; i++) {
      const a = x[i], b = x[i + lag];
      cross += a * b;
      power += a * a + b * b;
    }
    // Judge the middle lag as soon as both its neighbours are known.
    const l = m;
    m = r;
    r = power > 0 ? (2 * cross) / power : 0;
    if (lag <= first || m < 0.65 || m <= l || m < r) continue;
    // Interpolate *before* comparing peaks. A multiple of the true period
    // may happen to land closer to an integer sample. Prefer the shortest
    // near-tie, but let a full cycle beat a strong second harmonic.
    const offset = (0.5 * (l - r)) / (l - 2 * m + r);
    const peak = Math.min(1, m + 0.25 * (r - l) * offset);
    if (peak > confidence + 0.005) {
      confidence = peak;
      period = lag - 1 + offset;
      // Every peak is capped at one, so no later peak can win this tie.
      if (confidence + 0.005 >= 1) break;
    }
  }
  const hz = period ? rate / period : 0;
  // Leave room for vibrato at either edge of the 80–600 Hz range.
  return { hz, confidence: hz >= 75 && hz <= 635 ? confidence : 0 };
}

/** Find a steady 200 ms vowel. Indices refer to original samples, end exclusive. */
export function measureVowel(pcm: Float32Array, rate: number): { hz: number; start: number; end: number } {
  return vowelMeter(pcm.length, rate)(pcm);
}

/** Fit measures many synthesized trials with identical dimensions. Only
 * the filtered signal and hop powers survive until the next measurement. */
export function vowelMeter(length: number, rate: number) {
  if (!Number.isFinite(rate) || rate < 16000 || rate > 96000 ||
      !Number.isSafeInteger(length) || length < Math.floor(0.45 * rate) || length > 8 * rate) {
    throw new Error("Invalid recording");
  }
  // Keep at least 12 kHz. At lower rates a high voice's second harmonic
  // can be too coarsely sampled to distinguish adjacent peak heights.
  const stride = Math.round(rate / 16000);
  const x = new Float64Array(Math.ceil(length / stride));
  const fs = rate / stride;
  const hop = Math.round(0.02 * fs);
  const power = new Float64Array(Math.floor(length / (hop * stride)));
  return (pcm: Float32Array) => {
    if (pcm.length !== length) throw new Error("Invalid recording");
    downsample(pcm, rate, stride, x);
    return steadyWindow(x, power, fs, hop, stride);
  };
}

function steadyWindow(x: Float64Array, power: Float64Array, fs: number, hop: number, stride: number) {
  const count = power.length;
  const frames = [];
  for (let i = 0; i < count; i++) {
    let sum = 0;
    for (let j = i * hop; j < (i + 1) * hop; j++) sum += x[j] * x[j];
    power[i] = sum;
    if (i > 0) {
      const usable = Math.min(power[i], power[i - 1]) > hop * 1e-12;
      frames.push(usable ? pitch(x, (i - 1) * hop, (i + 1) * hop, fs) : null);
    }
  }

  // Nine overlapping frames span ten hops. Check individual hop powers
  // too: a strong periodic neighbour can mask a silent edge in a frame.
  let best = -Infinity;
  let result;
  windows: for (let i = 0; i + 10 <= count; i++) {
    let quiet = power[i], loud = power[i];
    let low = Infinity, high = 0, logSum = 0, confidence = 0;
    for (let j = i; j < i + 9; j++) {
      const frame = frames[j];
      if (!frame?.confidence) continue windows;
      quiet = Math.min(quiet, power[j + 1]);
      loud = Math.max(loud, power[j + 1]);
      low = Math.min(low, frame.hz);
      high = Math.max(high, frame.hz);
      logSum += Math.log(frame.hz);
      confidence += frame.confidence;
    }
    if (quiet < loud * 0.04 || high > 1.1 * low || confidence / 9 < 0.75) continue;
    const score = confidence / 9 - (high / low - 1) - 0.02 * Math.log(loud / quiet) + 0.005 * Math.log(quiet);
    if (score > best) {
      best = score;
      const start = i * hop * stride;
      result = { hz: Math.exp(logSum / 9), start, end: start + 10 * hop * stride };
    }
  }
  if (!result) throw new Error("No steady voiced interval");
  return result;
}
