//! A free-field microphone pair at a fixed world position relative to the
//! centre of the lips. All distances are metres. The three radiating flows
//! have already been differentiated and band-limited by the airway and the
//! decimators. Propagation is downstream of the singer: moving a microphone
//! cannot alter the pressure driving the folds.
use crate::airway::network::{is_denormal, tiny};
use crate::math::{PI, clamp, cos, lerp, sin, smoothstep, sqrt};

const AIR_SPEED: f64 = 343.0; // room air, distinct from the warm, humid airway
const REFERENCE: f64 = 0.50; // on-axis lip signal has unity gain here
const NEAREST: f64 = 0.10; // no point-source singularity inside the head
const FARTHEST: f64 = 5.0; // sqrt(3.2² + 3² + 2²) + 2 × 0.074 < 5
const MOVE: f64 = 0.010; // seconds for a change of setting

fn finite(x: f64, fallback: f64, lo: f64, hi: f64) -> f64 {
    if x.is_finite() { clamp(x, lo, hi) } else { fallback }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Placement {
    xyz: [f64; 3],
    width: f64,
    scale: f64,
    pitch: f64,
}

type Field = [[Path; 3]; 2]; // left / right × lips / nose / skin

impl Placement {
    fn field(self, fs: f64) -> Field {
        let [x, y, z] = self.xyz;
        // Express the receivers in head coordinates. Raising the chin
        // turns a source's forward axis up, so use the inverse rotation.
        let (c, s) = (cos(self.pitch), sin(self.pitch));
        let (front, up) = (y * c + z * s, z * c - y * s);
        // BodyParts3D 4.0 (DBCLS, CC BY 4.0). Relative to the lip centroid
        // FJ2814 use the midpoint of the alar cartilages FJ2554/2555 and
        // the hyoid FJ2772 as proxies for nasal and distributed wall sound.
        // The 30° downward nasal axis is an assumption.
        let k = self.scale;
        [x + 0.5 * self.width, x - 0.5 * self.width].map(|side| {
            let path = |forward: f64, vertical: f64, axis: Option<f64>| {
                let distance = sqrt(side * side + forward * forward + vertical * vertical).max(NEAREST);
                let shade = axis.map_or(0.0, |dot| clamp(0.5 - 0.5 * dot / distance, 0.0, 1.0));
                let gain = REFERENCE / distance * (1.0 - shade * (0.3 + 0.2 * shade));
                Path { delay: distance * fs / AIR_SPEED, gain, shade }
            };
            let (fy, fz) = (front - 0.0076 * k, up - 0.0265 * k);
            [
                path(front, up, Some(front)),
                path(fy, fz, Some(0.866_025_403_784_438_6 * fy - 0.5 * fz)),
                path(front + 0.0679 * k, up + 0.0275 * k, None),
            ]
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Path {
    delay: f64, // samples
    gain: f64,
    shade: f64, // 0 on axis, 1 behind the singer
}

/// Four-point Lagrange interpolation of the retarded pressure. Even at
/// 8 kHz the closest receiver is over two samples away, so the whole
/// stencil is causal. A linear interpolator would cut high frequencies
/// whenever a path happens to have a half-sample delay.
#[inline]
fn delayed(ring: &[[f64; 3]], head: usize, port: usize, delay: f64) -> f64 {
    let n = delay as usize;
    let f = delay - n as f64;
    let i = head.wrapping_sub(n);
    let mask = ring.len() - 1;
    let a = ring[i.wrapping_add(1) & mask][port];
    let b = ring[i & mask][port];
    let c = ring[i.wrapping_sub(1) & mask][port];
    let d = ring[i.wrapping_sub(2) & mask][port];
    let curvature = (2.0 - f) * (a - 2.0 * b + c) + (1.0 + f) * (b - 2.0 * c + d);
    lerp(b, c, f) + f * (f - 1.0) * curvature / 6.0
}

/// Two trapezoidal one-poles with an angular high-frequency shelf at
/// each stage. Approximate the broad trend of Monson et al. (2012),
/// https://pmc.ncbi.nlm.nih.gov/articles/PMC3407162/ (singing). Applying
/// horizontal directivity in elevation and to the nasal port is a model
/// choice. The diffuse skin contribution bypasses these filters.
#[inline]
fn shadow(mut x: f64, state: &mut [f64; 2], alpha: [f64; 2], shade: f64) -> f64 {
    for i in 0..2 {
        let change = (x - state[i]) * alpha[i];
        let low = state[i] + change;
        state[i] = low + change;
        tiny(&mut state[i]);
        x += [0.90, 0.40][i] * shade * (low - x);
    }
    x
}

#[derive(Clone, Debug)]
pub struct Microphone {
    fs: f64,
    placement: Placement,
    enabled: bool,
    ring: Vec<[f64; 3]>,
    head: usize,
    warmup: usize,
    wet: f64,
    increment: f64,
    from: Field,
    to: Field,
    pending: Option<Field>,
    motion: f64,
    mono: bool,
    alpha: [f64; 2],
    state: [[[f64; 2]; 2]; 2],
}

impl Microphone {
    /// Allocate only at construction, at the external (decimated) rate.
    pub fn new(fs: f64) -> Self {
        let fs = finite(fs, 48000.0, 8000.0, 768000.0);
        let length = ((FARTHEST * fs / AIR_SPEED).ceil() as usize + 3).next_power_of_two();
        Self {
            fs,
            placement: Placement::default(),
            enabled: false,
            ring: vec![[0.0; 3]; length],
            head: 0,
            warmup: 0,
            wet: 0.0,
            increment: 1.0 / (MOVE * fs),
            from: Field::default(),
            to: Field::default(),
            pending: None,
            motion: 1.0,
            mono: true,
            alpha: [1100.0, 4000.0].map(|hz| PI * hz / (fs + PI * hz)),
            state: [[[0.0; 2]; 2]; 2],
        }
    }

    /// x positive toward the singer's right, y forward, z up. The pair
    /// faces the singer, so its left capsule has the larger x. Width is
    /// the full capsule spacing. Pitch is head rotation in radians, chin
    /// up positive. Repeated control ticks do not restart a transition.
    pub fn configure(&mut self, enabled: bool, xyz: [f64; 3], width: f64, scale: f64, pitch: f64) {
        let was_active = self.active();
        self.enabled = enabled;
        if !enabled {
            return;
        }
        let placement = Placement {
            xyz: [finite(xyz[0], 0.0, -3.0, 3.0), finite(xyz[1], REFERENCE, -3.0, 3.0), finite(xyz[2], 0.0, -2.0, 2.0)],
            width: finite(width, 0.0, 0.0, 0.4),
            scale: finite(scale, 1.0, 0.5, 2.0),
            pitch: finite(pitch, 0.0, -PI, PI),
        };
        if was_active && self.placement == placement {
            return;
        }
        self.placement = placement;
        let field = placement.field(self.fs);
        if !was_active {
            self.to = field;
            self.mono = field[0] == field[1];
            self.motion = 1.0;
            self.pending = None;
            self.state = [[[0.0; 2]; 2]; 2];
            // Entering mid-phrase: replace enough history for every tap
            // before fading in. Never play samples from an earlier take.
            self.warmup = (FARTHEST * self.fs / AIR_SPEED).ceil() as usize + 3;
        } else {
            // Coalesce quick edits, never lose the last one.
            self.pending = Some(field);
        }
    }

    /// Start in the selected position with a silent past. Unlike a live
    /// switch, this preserves propagation delay from the very first sound.
    pub fn clear(&mut self) {
        self.ring.fill([0.0; 3]);
        self.head = 0;
        self.warmup = 0;
        self.wet = if self.enabled { 1.0 } else { 0.0 };
        self.motion = 1.0;
        if let Some(field) = self.pending.take() {
            self.to = field;
        }
        self.mono = self.to[0] == self.to[1];
        self.state = [[[0.0; 2]; 2]; 2];
    }

    /// Bypass only after the transition back to dry is complete.
    #[inline]
    pub fn active(&self) -> bool {
        self.enabled || self.wet > 0.0
    }

    /// One sample of [mouth, nose, skin] pressure to [left, right].
    #[inline]
    pub fn process(&mut self, mut radiated: [f64; 3]) -> [f64; 2] {
        let dry = radiated[0] + radiated[1] + radiated[2];
        if !self.active() {
            return [dry; 2];
        }
        for v in &mut radiated {
            tiny(v);
        }
        let head = self.head;
        self.ring[head] = radiated;
        self.head = (head + 1) & (self.ring.len() - 1);
        if self.warmup != 0 {
            self.warmup -= 1;
            return [dry; 2];
        }
        self.wet = if self.enabled { (self.wet + self.increment).min(1.0) } else { (self.wet - self.increment).max(0.0) };
        if self.motion == 1.0
            && let Some(next) = self.pending.take()
        {
            self.from = self.to;
            self.to = next;
            self.mono &= next[0] == next[1];
            self.motion = 0.0;
        }
        if self.motion < 1.0 {
            self.motion = (self.motion + self.increment).min(1.0);
            if self.motion == 1.0 {
                self.mono = self.to[0] == self.to[1];
            }
        }
        let t = smoothstep(0.0, 1.0, self.motion);
        let mut stereo = [0.0; 2];
        for (ch, out) in stereo.iter_mut().enumerate().take(if self.mono { 1 } else { 2 }) {
            for port in 0..3 {
                let goal = self.to[ch][port];
                let read = |delay| delayed(&self.ring, head, port, delay);
                let (mut v, shade) = if self.motion == 1.0 {
                    (read(goal.delay) * goal.gain, goal.shade)
                } else {
                    let old = self.from[ch][port];
                    // Follow small physical displacements with a moving
                    // delay. For jumps over 4 cm, crossfade the two paths
                    // rather than sweeping through intermediate pitches.
                    let value = if (goal.delay - old.delay).abs() < 0.04 * self.fs / AIR_SPEED {
                        read(lerp(old.delay, goal.delay, t)) * lerp(old.gain, goal.gain, t)
                    } else {
                        lerp(read(old.delay) * old.gain, read(goal.delay) * goal.gain, t)
                    };
                    (value, lerp(old.shade, goal.shade, t))
                };
                if port != 2 {
                    v = shadow(v, &mut self.state[ch][port], self.alpha, shade);
                }
                *out += v;
            }
            if self.wet < 1.0 {
                *out = lerp(dry, *out, smoothstep(0.0, 1.0, self.wet));
            }
        }
        if self.mono {
            self.state[1] = self.state[0];
            stereo[1] = stereo[0];
        }
        stereo
    }

    pub fn denormals(&self) -> usize {
        self.state.iter().flatten().flatten().chain(self.ring.iter().flatten()).filter(|x| is_denormal(**x)).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::{TAU, log10};

    const FS: f64 = 34300.0; // one sample per centimetre
    const FRONT: [f64; 3] = [0.0, REFERENCE, 0.0];

    fn pair(xyz: [f64; 3], width: f64, pitch: f64) -> Microphone {
        let mut mic = Microphone::new(FS);
        mic.configure(true, xyz, width, 1.0, pitch);
        mic.clear();
        mic
    }

    #[test]
    fn flight_time_and_pressure_follow_range_including_fractional_samples() {
        for r in [0.1, 0.25, REFERENCE, 0.505, 1.0, 2.7284] {
            let mut mic = pair([0.0, r, 0.0], 0.0, 0.0);
            let (mut sum, mut moment) = (0.0, 0.0);
            let delay = r * FS / AIR_SPEED;
            for i in 0..310 {
                let [l, right] = mic.process([if i == 0 { 1.0 } else { 0.0 }, 0.0, 0.0]);
                assert_eq!(l, right);
                if (i as f64 - delay).abs() >= 2.0 {
                    assert_eq!(l, 0.0);
                }
                sum += l;
                moment += l * i as f64;
            }
            assert!((sum - REFERENCE / r).abs() < 1e-12);
            assert!((moment / sum - delay).abs() < 1e-10);
        }
    }

    #[test]
    fn mirror_swaps_capsules_and_positive_x_hears_the_singer_on_the_right() {
        let mut a = pair([0.6, 0.85, 0.25], 0.18, 0.2);
        let mut b = pair([-0.6, 0.85, 0.25], 0.18, 0.2);
        let mut peaks = [(0, 0.0); 2];
        for i in 0..1200 {
            let input = if i % 400 == 0 { [[1.0, 0.0, 0.0], [0.0, 0.6, 0.0], [0.0, 0.0, 0.3]][i / 400] } else { [0.0; 3] };
            let [l, r] = a.process(input);
            assert_eq!(b.process(input), [r, l]);
            for (peak, x) in peaks.iter_mut().zip([l, r]) {
                if x.abs() > peak.1 {
                    *peak = (i, x.abs());
                }
            }
        }
        assert!(peaks[1].0 < peaks[0].0 && peaks[1].1 > peaks[0].1);
    }

    #[test]
    fn ports_arrive_separately_and_rotate_with_the_head() {
        let mut arrivals = [0; 3];
        for port in 0..3 {
            let mut a = pair(FRONT, 0.0, 0.0);
            let mut b = pair([0.0, 0.0, REFERENCE], 0.0, PI / 2.0);
            let mut peak = 0.0;
            for i in 0..200 {
                let mut input = [0.0; 3];
                if i == 0 {
                    input[port] = 1.0;
                }
                let x = a.process(input)[0];
                assert!((x - b.process(input)[0]).abs() < 1e-12);
                if x > peak {
                    peak = x;
                    arrivals[port] = i;
                }
            }
        }
        assert_eq!(arrivals, [50, 49, 57]);
    }

    #[test]
    fn horizontal_lip_directivity_tracks_the_broad_singing_trend() {
        // Monson et al., singing, dB relative to 0°. Broad tolerances
        // because these are octave bands in an ensemble of real voices.
        for (hz, side, back) in [(500.0, -1.8, -6.3), (4000.0, -6.1, -18.6), (8000.0, -9.6, -26.8)] {
            for (xyz, target) in [([REFERENCE, 0.0, 0.0], side), ([0.0, -REFERENCE, 0.0], back)] {
                let mut mic = pair(xyz, 0.0, 0.0);
                let mut energy = 0.0;
                for i in 0..3773 {
                    let y = mic.process([sin(TAU * hz * i as f64 / FS), 0.0, 0.0])[0];
                    if i >= 343 {
                        energy += y * y;
                    }
                }
                let db = 10.0 * log10(2.0 * energy / 3430.0);
                assert!((db - target).abs() < 3.0, "{hz} Hz, {xyz:?}, got {db} dB");
            }
        }
    }

    #[test]
    fn live_edits_coalesce_and_repeated_ticks_leave_the_final_position_intact() {
        let mut a = pair([0.1, 0.5, 0.0], 0.2, 0.0);
        let mut b = a.clone();
        let mut last = [0.0; 2];
        for i in 0..4000 {
            let pos = if i < 1600 { [if i % 68 == 0 { 3.0 } else { 0.1 }, 0.0, 0.0] } else { FRONT };
            if i >= 500 {
                a.configure(true, pos, 0.0, 1.0, 0.0);
                if i % 68 <= 1 || i == 500 || i == 1600 {
                    b.configure(true, pos, 0.0, 1.0, 0.0);
                }
            }
            let out = a.process([0.1, 0.0, 0.0]);
            assert_eq!(out, b.process([0.1, 0.0, 0.0]));
            if i >= 500 {
                for ch in 0..2 {
                    assert!((out[ch] - last[ch]).abs() < 0.005);
                }
            }
            last = out;
        }
        assert_eq!(last, [0.1; 2]);
    }

    #[test]
    fn live_bypass_and_reset_never_replay_a_previous_take() {
        let mut mic = Microphone::new(FS);
        let xyz = [3.0, 3.0, 2.0];
        assert!(!mic.active());
        assert_eq!(mic.process([0.4, 0.2, -0.1]), [0.4 + 0.2 - 0.1; 2]);
        mic.configure(true, xyz, 0.4, 1.0, 0.0);
        mic.clear();
        for _ in 0..1000 {
            mic.process([0.1; 3]);
        }
        mic.configure(false, xyz, 0.4, 1.0, 0.0);
        assert!(mic.active());
        for _ in 0..400 {
            mic.process([0.1; 3]);
        }
        assert!(!mic.active());
        mic.configure(true, xyz, 0.4, 1.0, 0.0);
        for _ in 0..1100 {
            assert_eq!(mic.process([0.0; 3]), [0.0; 2]);
        }
        mic.process([1.0; 3]);
        mic.configure(true, FRONT, 0.0, 1.0, 0.0);
        mic.clear();
        let mut fresh = pair(FRONT, 0.0, 0.0);
        for _ in 0..550 {
            assert_eq!(mic.process([0.1; 3]), fresh.process([0.1; 3]));
        }
    }

    #[test]
    fn extremes_are_bounded_and_do_not_reallocate() {
        for fs in [f64::NAN, -1.0, 8000.0, 16000.0, 44100.0, 48000.0, 96000.0, 192000.0, 768000.0, f64::MAX] {
            let mut mic = Microphone::new(fs);
            let ptr = mic.ring.as_ptr();
            for xyz in [[0.0; 3], [3.0, 3.0, 2.0], [f64::MAX, -1e10, 1e20], [f64::NAN, f64::INFINITY, 0.0]] {
                mic.configure(true, xyz, f64::MAX, 2.0, -4.0);
                mic.clear();
                for _ in 0..mic.ring.len() + 1 {
                    let stereo = mic.process([0.1, -0.2, 1e-309]);
                    assert!(stereo.iter().all(|x| x.abs() < 2.0));
                }
                assert_eq!(ptr, mic.ring.as_ptr());
                assert_eq!(mic.denormals(), 0);
            }
        }
    }
}
