//! Coordination of pressure and articulation with the mechanical folds.
//! Score times and the caller's gesture targets stay unchanged.
use super::human_voice::VoiceSource;
use crate::anatomy::human::{ArticKey, JAW_MAX, tongue_body_in_head, tongue_body_in_jaw};
use crate::control::score::{Blended, ControlKey, Gesture, GestureScore, N_CONTROL, activation};
use crate::math::{clamp, exp, js_max, js_min, pow, smoothstep, sqrt};
use crate::phonetics::sing::{ENTRY_INTONATION, fit_exhale};
use crate::sources::tissue::TissueState;
use crate::phonetics::planner::{EXHALE_LABEL, LIGHT_TAP_SPEED, VOICED_FRICATION_LABEL, exhale_end};

fn sung_pitch(g: &Gesture) -> bool {
    g.strength >= 6.0 && g.tag.is_none() && g.targets.has(ControlKey::F0) && g.label_str() == "pitch"
}

#[derive(Clone, Copy, Debug)]
struct ReleaseBoundary {
    times: (f64, f64),
    count: usize,
    until: f64,
}

/// A short rest can split a song into two calls to the planner. The first
/// call then cannot see the next onset. Keep the submitted score intact:
/// gesture chunks can arrive in any order, even after the release begins.
#[derive(Clone, Debug, Default)]
pub(super) struct PhraseRelease {
    // Rapid short phrases can have several simultaneous releases.
    boundaries: [Option<ReleaseBoundary>; 4],
}

impl PhraseRelease {
    pub fn invalidate(&mut self) {
        self.boundaries.fill(None);
    }

    fn next(score: &GestureScore, g: &Gesture, end: f64, check_breath: bool) -> f64 {
        // Every pitched segment of a song has its own interval, including
        // unvoiced consonants. A consonant may even start before the
        // preceding short vowel. Look past its end, not for a later beat.
        let mut found = false;
        let mut until = g.end();
        let mut breath = !check_breath;
        for p in score.candidates(end, until) {
            if !sung_pitch(p) {
                if !breath && (p.t1 - end).abs() < 1e-6 && p.tag.is_none()
                    && p.targets.has(ControlKey::BREATH) && p.label_str() == "breath"
                {
                    breath = true;
                }
                continue;
            }
            if (p.t1 - end).abs() < 1e-6 {
                found = true;
            } else if p.t1 > end && p.t0 < until {
                until = p.t0;
            }
        }
        if found && breath { until } else { g.end() }
    }

    /// Use the same shortened release for pressure and glottal opening.
    /// Only the latter is blended by gesture strength.
    pub fn weight(&mut self, score: &GestureScore, posture: &mut SingingPosture, g: &Gesture, a: f64, natural: f64, t: f64) -> f64 {
        let adjust = |p: &mut SingingPosture, g: &Gesture, a| {
            if natural > 0.0 { p.add(g, a, natural, t) } else { a }
        };
        if g.targets.has(ControlKey::ABDUCTION) && let Some((end, check_breath)) = exhale_end(g) {
            let times = (g.t0, g.t1);
            let count = score.size();
            let until = match self.boundaries.iter().flatten().find(|b| b.times == times && b.count == count) {
                Some(b) => b.until,
                None => {
                    let at = Self::next(score, g, end, check_breath);
                    self.boundaries.rotate_right(1);
                    self.boundaries[0] = Some(ReleaseBoundary { times, count, until: at });
                    at
                }
            };
            if until < g.end() {
                let mut short = *g;
                if !fit_exhale(&mut short, until) || t >= until {
                    return 0.0;
                }
                return adjust(posture, &short, activation(&short, t)) * (short.strength / g.strength);
            }
        }
        adjust(posture, g, a)
    }
}

/// The breath the singer prepared for this vowel. Sample its planned
/// strength once, before it peaks. A knot may leave the score while
/// the note is still sounding.
#[derive(Clone, Copy, Debug)]
pub(super) struct PreparedBreath {
    middle: f64,
    above_rest: f64,
}

impl PreparedBreath {
    /// A later chunk of the score can complete the planned swell.
    /// An unrelated addition must not discard an already pruned knot.
    pub fn affected(&self, g: &Gesture) -> bool {
        g.targets.has(ControlKey::BREATH) && g.tag.is_none() && g.label_str() == "breath" && activation(g, self.middle) > 0.0
    }

    fn read(score: &GestureScore, middle: f64) -> Self {
        let (mut weight, mut sum) = (0.0, 0.0);
        for g in score.active_at(middle) {
            if g.tag.is_none()
                && g.label_str() == "breath"
                && let Some(level) = g.targets.get(ControlKey::BREATH)
            {
                let w = activation(g, middle) * g.strength;
                weight += w;
                sum += level * w;
            }
        }
        let above_rest = if weight > 0.0 { js_max(0.0, sum / weight - 1.0) } else { 0.0 };
        Self { middle, above_rest }
    }
}

/// Residual rotation at the cricothyroid joint, not a second pitch clock.
/// The command comes from the existing signed intonation of the first
/// vowel. The correction waits for *measured* phonation, not score time.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct FoldPreparation {
    tilt: f64, // radians, positive lengthens
    drive: f64,
    start: Option<u32>,
    middle: f64,
    sensed: f64,
}

impl FoldPreparation {
    pub fn step(&mut self, posture: &SingingPosture, s: &VoiceSource, tissue: &TissueState, age: f64, dt: f64) -> f64 {
        if age == 0.0 || age >= 0.420 || posture.entry == 0.0 || s.lungs <= 0.0 || s.lung_support <= 0.0 || !s.voiced || s.pressure <= 0.0 {
            *self = Self::default();
            return 1.0;
        }
        if self.middle != posture.middle {
            *self = Self { middle: posture.middle, ..Self::default() };
        }
        let cue = posture.approach > 0.0 && posture.nominal > 0.0 && (posture.cue_at - posture.onset).abs() < 0.060;
        if self.start.is_none() && !cue {
            return 1.0;
        }
        // Require air-driven cycles, even for a late start after a
        // consonant. A silent opening does not advance the correction.
        let start = *self.start.get_or_insert(tissue.cycles);
        if tissue.cycles.wrapping_sub(start) >= 8 {
            self.sensed += dt * tissue.voicing;
        }
        // A pressed attack settles sooner. These are model choices.
        let delay = 0.070 - 0.040 * clamp(s.onset, -1.0, 1.0);
        if self.sensed >= delay {
            self.drive *= 0.040 / (0.040 + dt);
        } else if cue {
            // The planner doubles the excursion to blend it with the
            // equally weighted note. Recover the intended deviation.
            let mismatch = 0.5 * (posture.approach / posture.nominal - 1.0);
            self.drive = clamp(0.85 * mismatch, -0.010, 0.010);
        }
        self.tilt += dt / (0.030 + dt) * (self.drive - self.tilt);
        if self.tilt == 0.0 {
            return 1.0;
        }
        // Project the anterior insertion's motion onto the ligament:
        // BodyParts3D lever arm / chord ≈ 11.48 / 13.45 mm. Use the
        // first octave's 13–14% elongation as a local motor gain only.
        let strain = 0.85 * self.tilt;
        let mix = posture.entry * clamp(s.lung_support, 0.0, 1.0) * clamp(s.lungs, 0.0, 1.0)
            * smoothstep(0.420, 0.295, age);
        // Transfer control gradually as the score's preparation ends.
        // At its peak the scored cue already owns the full departure.
        let residual = if cue { 1.0 - posture.cue_weight } else { 1.0 };
        pow(2.0, mix * residual * strain / 0.135)
    }

    pub fn active(&self) -> bool {
        self.start.is_some()
    }
}

/// A reference contrast for /a/, chosen independently of the singer.
/// The order also defines the numerical profile in the browser.
#[derive(Default, Clone, Copy, Debug, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VowelProfile {
    #[default]
    Mean,
    Soprano,
    Mezzo,
    Tenor,
    Baritone,
}

impl VowelProfile {
    pub const ALL: [Self; 5] = [Self::Mean, Self::Soprano, Self::Mezzo, Self::Tenor, Self::Baritone];

    /// Echternach et al. (2016), Fig. 5, CC BY 4.0, see docs/whole-body.md.
    /// Within each pitch subtract mf from pp and ff, average the paired
    /// differences, then convert to reference cm. Lip opening, jaw opening
    /// and downward travel of the larynx. Some soft contrasts change sign.
    fn offsets(self, pressure: f64) -> [f64; 3] {
        let (soft, loud) = match self {
            Self::Mean     => ([-0.155, -0.044, -0.069], [0.685, 0.364, 0.530]),
            Self::Soprano  => ([-0.162, -0.044, -0.097], [0.616, 0.417, 0.309]),
            Self::Mezzo    => ([-0.495, -0.541, -0.541], [0.881, 0.539, 0.520]),
            Self::Tenor    => ([ 0.096,  0.177,  0.313], [0.453, 0.210, 0.878]),
            Self::Baritone => ([-0.055,  0.232,  0.058], [0.814, 0.272, 0.488]),
        };
        // Assumed pressure landmarks, independent of scanner audio level.
        if pressure < 9.0 {
            let gain = clamp((9.0 - pressure) / 2.5, 0.0, 1.0);
            soft.map(|x| gain * x)
        } else {
            let gain = clamp((pressure - 9.0) / 3.0, 0.0, 1.0);
            loud.map(|x| gain * x)
        }
    }
}

#[derive(Default, Clone, Copy, Debug)]
pub(crate) struct VowelDynamics {
    pub amount: f64,
    pub profile: VowelProfile,
}

/// The two pitch ramps can arrive in either order. Only their share of
/// the pitch blend moves. Intonation, vibrato and the gesture times stay put.
#[derive(Clone, Copy)]
struct PitchRamp {
    start: f64,
    end: f64,
    rise: f64,
    fall: f64,
    weight: f64,
    hz: f64,
}

impl PitchRamp {
    /// Change in weighted Hz, before division by the total active weight.
    fn transfer(self, next: Self) -> f64 {
        let gap = next.start - self.end;
        let window = js_min(self.fall, next.rise);
        if gap < -1e-6 || window <= 0.0 || gap >= window {
            return 0.0;
        }
        let jump = next.hz - self.hz;
        let span = smoothstep(0.048, 0.25, jump.abs() / js_max(1.0, js_max(self.hz, next.hz)));
        let short = smoothstep(0.400, 0.150, js_min(self.end - self.start, next.end - next.start));
        let overlap = smoothstep(1.0, 0.45, gap / window);
        let both = self.weight + next.weight;
        let u = next.weight / both;
        // Stay with the outgoing pitch at the edge of the ramp, then
        // commit to the next one early enough for the folds to follow.
        overlap * span * short * both * jump * (smoothstep(0.26, 0.62, u) - u)
    }
}

#[derive(Default)]
enum Handoff {
    #[default]
    Empty,
    One(PitchRamp),
    Pair(f64),
    Ambiguous,
}

impl Handoff {
    fn add(&mut self, g: &Gesture, activation: f64) {
        let note = PitchRamp {
            start: g.t0, end: g.t1, rise: g.ramp_in, fall: g.ramp_out,
            weight: g.strength * activation, hz: g.targets.get(ControlKey::F0).unwrap_or(0.0),
        };
        *self = match *self {
            Self::Empty => Self::One(note),
            Self::One(first) if first.start < note.start => Self::Pair(first.transfer(note)),
            Self::One(first) => Self::Pair(note.transfer(first)),
            _ => Self::Ambiguous,
        };
    }
}

/// A stop may still be closing when the next consonant starts.
#[derive(Clone, Copy)]
struct StopReturn {
    weight: f64,
    target: f64,
    progress: f64,
}

impl StopReturn {
    fn adduct(self, air: &mut Blended, drive: f64) {
        let other = air.weight - self.weight;
        // A second opening takes over once it can drive abduction
        // alone (weight 2), or carries as much weight as this stop.
        let limit = js_min(2.0, self.weight);
        if other >= limit || air.weight <= 0.0 {
            return;
        }
        let keep = smoothstep(0.5 * drive, drive, 1.0 - self.progress);
        if other <= 0.0 {
            air.value *= keep;
        } else {
            // Fade just the stop's share of the weighted sum. Switching
            // on the first nonzero weight can reopen it in a single tick.
            let share = self.weight / air.weight * smoothstep(limit, 0.0, other);
            air.value -= share * self.target * (1.0 - keep);
        }
    }
}

#[derive(Default)]
pub(super) struct SingingPosture {
    pub(super) scored_pitch: bool,
    handoff: Handoff,
    carry: f64,
    voiced_air: f64,
    open_a: f64,
    close_front: f64,
    mid_front: f64,
    close_back: f64,
    mid_back: f64,
    palatal: f64,
    release: f64,
    other_opening: f64,
    stop_return: Option<StopReturn>,
    // Fractions of the breath taken up by the working folds this tick.
    pickup: f64,
    settled: f64,
    support: f64,
    pub(super) hold: f64,
    pub(super) entry: f64,
    nominal: f64,
    approach: f64,
    cue_at: f64,
    cue_weight: f64,
    onset: f64,
    middle: f64,
}

impl SingingPosture {
    /// Prepare for part of a planned swell on a held note. The
    /// pitch gesture has strength 6 for notes, 1 for speech. Tagged
    /// keys have no known end. Release the compensation before a
    /// following note and keep the onset and the breath itself intact.
    pub fn prepare(&self, score: &GestureScore, saved: &mut Option<PreparedBreath>, pressure: f64, limit: f64) -> f64 {
        if self.hold == 0.0 {
            return 0.0;
        }
        self.hold * js_min(limit * 0.5, pressure * self.planned(score, saved))
    }

    fn planned(&self, score: &GestureScore, saved: &mut Option<PreparedBreath>) -> f64 {
        let breath = match *saved {
            Some(b) if b.middle == self.middle => b,
            _ => PreparedBreath::read(score, self.middle),
        };
        *saved = Some(breath);
        breath.above_rest
    }

    /// The phrase and vowel can both start below their sustained level.
    /// Recruit the abdominal wall for a *planned* rise, and let it relax
    /// as the score catches up. Do not lift a deliberately quiet vowel.
    pub fn abdominal_drive(&self, score: &GestureScore, saved: &mut Option<PreparedBreath>, breath: f64, age: f64, folds: &FoldPreparation) -> f64 {
        if self.entry == 0.0 || age <= 0.0 || age >= 0.420 || breath <= 0.0 || self.other_opening > 0.0 || self.release > 0.0 {
            return 0.0;
        }
        let rise = self.planned(score, saved);
        let deficit = js_max(0.0, 1.0 + rise - breath);
        // A consonant can consume much of the opening before the folds
        // get to work. Start easing the effort on the same evidence as
        // the tilt correction. Phrase time still bounds the whole cue.
        let hold = 0.35 + 0.65 * smoothstep(0.280, 0.130, folds.sensed);
        self.entry * smoothstep(0.0, 0.08, rise) * smoothstep(0.420, 0.305, age)
            * smoothstep(0.50, 0.78, breath) * js_min(0.25, deficit) * hold
    }

    pub fn add(&mut self, g: &Gesture, activation: f64, natural: f64, t: f64) -> f64 {
        let note = sung_pitch(g);
        self.scored_pitch |= note;
        if note && activation > 0.0 {
            self.handoff.add(g, activation);
        } else if g.tag.is_some() && g.targets.has(ControlKey::F0) {
            self.handoff = Handoff::Ambiguous;
        }
        // A legato overshoot also has label "intonation" and may be
        // only 6 ms from a pitch change. Recognise the opening ramp.
        if g.t0 == g.t1 && g.tag.is_none() && g.strength == 6.0
            && (g.ramp_in - ENTRY_INTONATION.0).abs() < 1e-6
            && (g.ramp_out - ENTRY_INTONATION.1).abs() < 1e-6
            && g.label_str() == "intonation"
        {
            self.cue_weight = activation;
            self.approach = g.targets.get(ControlKey::F0).unwrap_or(0.0);
            self.cue_at = g.t0;
        }
        let duration = g.t1 - g.t0;
        if duration > 0.38 && note {
            let arrive = smoothstep(0.100, 0.250, t - g.t0);
            let release = smoothstep(0.150, 0.375, g.t1 - t);
            let sustained = activation * smoothstep(0.38, 0.70, duration);
            let w = sustained * arrive * release;
            let entry = sustained * release;
            if w > self.hold || (self.hold == 0.0 && entry > self.entry) {
                self.hold = w;
                self.entry = entry;
                self.nominal = g.targets.get(ControlKey::F0).unwrap_or(0.0);
                self.onset = g.t0;
                self.middle = (g.t0 + g.t1) * 0.5;
            }
        }
        if let Some(air) = g.targets.get(ControlKey::ABDUCTION) {
            if g.tag.is_none() && g.label_str() == VOICED_FRICATION_LABEL {
                self.voiced_air += activation * g.strength * air;
            }
            // The 150 ms release may be shortened to 90 ms by a
            // supported note. A quick breath opens in only 30 ms.
            if g.label_str() == EXHALE_LABEL && g.ramp_in > 0.08 {
                self.release = js_max(self.release, activation);
            } else {
                self.other_opening += g.strength * activation;
                // Only the planner's full closing ramp. A shortened
                // aspiration or an unaspirated stop already closes early.
                if t > g.t1 && g.ramp_out == 0.045 && g.strength == 6.0
                    && g.tag.is_none() && g.label_str() == "aspiration"
                {
                    // Only the strongest return can outweigh all other openings.
                    let weight = g.strength * activation;
                    if self.stop_return.is_none_or(|prev| prev.weight < weight) {
                        self.stop_return = Some(StopReturn { weight, target: air, progress: (t - g.t1) / g.ramp_out });
                    }
                }
            }
        }
        if g.targets.get(ArticKey::Jaw).is_some() {
            let weight = activation * g.strength;
            match g.label_str() {
                "a" | "a̠" | "ɑ" => self.open_a += weight,
                "i\u{31d}" => self.close_front += weight,
                "e̞" => self.mid_front += weight,
                "ɯ̠" => self.close_back += weight,
                "o\u{31d}" => self.mid_back += weight,
                "j\u{31e}" => self.palatal = js_max(self.palatal, activation),
                _ => {}
            }
        } else if g.targets.get(ArticKey::TtY).is_some() && g.label_str() == "ɾ" && g.speed == Some(LIGHT_TAP_SPEED) {
            // A tap brushes past the same target as a held /d/. Keep
            // the strike but relax the approach and the release.
            return activation * (1.0 - natural * (1.0 - activation));
        }
        activation
    }

    /// The vocal processes are still converging as expiration starts.
    /// Approximate the wedge from the change in inter-ligament separation
    /// along the BodyParts3D model: 13.30 × (5.66 − 1.62) / 2 mm².
    /// Use only a fraction at breath onset. The posterior air passage
    /// narrows more slowly than the vibrating edge.
    pub fn adduction(&self, s: &VoiceSource, age: f64, length: f64, scale: f64) -> (f64, f64) {
        if !self.scored_pitch || age <= 0.0 || age >= 0.180 || s.lungs <= 0.0 || !s.voiced || s.pressure <= 0.0 {
            return (0.0, 0.0);
        }
        let mix = clamp(s.natural, 0.0, 1.0) * clamp(s.lungs, 0.0, 1.0) * clamp(s.lung_support, 0.0, 1.0);
        let fraction = 0.12 * (1.0 - clamp(s.onset.abs(), 0.0, 1.0));
        let area = 0.268 * length * scale * fraction * mix * smoothstep(0.180, 0.125, age);
        let elapsed = age / clamp(length, 0.55, 1.20);
        let edge = 0.40 * area * exp(-elapsed / 0.026);
        let back = 0.60 * area * exp(-elapsed / 0.042);
        (edge + back, back)
    }

    /// Part of the scored opening carries air behind the vibrating edge.
    /// Spreading the whole length interrupted the voice in が, ば and じ.
    /// Only assign the voiced fricative's share of an overlapping opening.
    /// The fraction is a model estimate (cf. Elie & Laprie, 2017).
    pub fn fricative_gap(&self, ab: Blended, opening: f64, natural: f64) -> f64 {
        if !self.scored_pitch || self.voiced_air <= 0.0 || ab.value <= 0.0 || ab.weight <= 0.0 {
            return 0.0;
        }
        let share = js_min(1.0, self.voiced_air / (ab.value * ab.weight));
        0.5 * natural * (share * opening)
    }

    /// Approximate the singer's posture at a given effort in template cm.
    /// Use the intended driving pressure, independent of the instantaneous
    /// pressure oscillations and the planned swell. The jaw carries the
    /// tongue, while the root and larynx move with the available aperture.
    pub fn forte(&self, b: &mut [Blended; N_CONTROL], pressure: f64, natural: f64, response: VowelDynamics) {
        use ArticKey::*;
        if !self.scored_pitch || (pressure <= 9.0 && (response.amount == 0.0 || self.open_a == 0.0)) {
            return;
        }
        let breath = b[ControlKey::BREATH.index()];
        if breath.value <= 0.0 || b[LipAp.index()].value <= 0.0 {
            return;
        }
        let (common, strongest) = vowel_weights(b);
        let vowel = js_min(js_min(common, breath.weight), 1.0 - (strongest - common));
        if vowel <= 0.0 {
            return;
        }
        let drive = natural * vowel * clamp((pressure - 9.0) / 3.0, 0.0, 1.0);
        let lips = smoothstep(0.0, 1.2, b[LipAp.index()].value);
        let jaw = smoothstep(0.02, 1.0, b[Jaw.index()].value);
        let mut lip_opening = 0.26 * drive * lips;
        let mut jaw_opening = 0.16 * drive * jaw;
        let mut lowering = 0.10 * drive * jaw;
        if response.amount > 0.0 && self.open_a > 0.0 {
            // Blend once. Give an overlapping vowel its own share.
            let share = response.amount * js_min(1.0, self.open_a / common);
            let [lip, mandible, down] = response.profile.offsets(pressure);
            let effort = natural * vowel;
            lip_opening += share * (effort * lips * lip - lip_opening);
            jaw_opening += share * (effort * jaw * mandible - jaw_opening);
            lowering += share * (effort * jaw * down - lowering);
        }
        b[LipAp.index()].value += lip_opening;
        b[Jaw.index()].value = clamp(b[Jaw.index()].value + jaw_opening, 0.0, JAW_MAX);
        b[Root.index()].value += 0.11 * drive * jaw;
        b[Larynx.index()].value -= lowering;
    }

    /// At high F0 the jaw opens to raise the first resonance, but い/え
    /// and う/お can then share it. Advance the tongue on close vowels
    /// and leave more room below the palate on their mid neighbours.
    pub fn shape(&mut self, b: &mut [Blended; N_CONTROL], scale: f64, natural: f64) {
        use ArticKey::*;
        let f0 = b[ControlKey::F0.index()];
        let pitch = f0.value * scale;
        let drive = natural * smoothstep(285.0, 454.0, pitch);
        let mid = self.mid_front + self.mid_back;
        let close = self.close_front + self.close_back;
        if f0.weight <= 0.0 || mid + close <= 0.0 {
            return;
        }
        // After い the reduced intervocalic glide can be more open
        // than the vowel itself. Approach the full [j] briefly, then
        // let the tongue go as the outgoing vowel loses its weight.
        if self.palatal > 0.0 {
            b[TbY.index()].value += 0.30 * natural * self.palatal * js_min(1.0, self.close_front);
        }
        // Yield while a consonant owns any of these articulators.
        let (least, most) = vowel_weights(b);
        let vowel = js_min(least, 1.0 - (most - least)) / js_max(1.0, most);
        if vowel <= 0.0 || b[LipAp.index()].value <= 0.0 {
            return;
        }
        self.support = 0.16 * natural * close * vowel * smoothstep(360.0, 200.0, pitch);
        let k = drive * vowel;
        if k <= 0.0 {
            return;
        }
        // cm in the template head. A jaw rotation must not also carry
        // the tongue back, which could close the pharynx.
        let jaw = b[Jaw.index()].value;
        let to = clamp(jaw + k * (0.60 * mid + 0.26 * self.mid_front), 0.0, JAW_MAX);
        let h = tongue_body_in_head(jaw, b[TbX.index()].value, b[TbY.index()].value);
        let dx = 0.20 * self.close_front + 0.26 * self.close_back - 0.12 * self.mid_front - 0.07 * self.mid_back;
        let lift = smoothstep(415.0, 555.0, pitch) * self.close_front;
        let dy = 0.08 * close - 0.12 * lift - 0.38 * mid - 0.18 * self.mid_front;
        let tongue = tongue_body_in_jaw(to, h.x + k * dx, h.y + k * dy);
        b[Jaw.index()].value = to;
        b[TbX.index()].value = tongue.x;
        b[TbY.index()].value = tongue.y;
        b[LipAp.index()].value += k * 0.27 * mid;
        b[LipProt.index()].value -= k * 0.10 * self.close_back;
        b[Larynx.index()].value += k * (0.36 * lift + 0.18 * self.mid_front);
    }

    /// Restrict automatic lightening to supported mechanical singing.
    /// Leave the threshold of phonation and the loud register alone.
    pub fn can_lighten(s: &VoiceSource) -> bool {
        s.voiced && s.tissue >= 0.5 && s.natural > 0.0 && s.lungs > 0.0 && s.lung_support > 0.0
            && s.pressure > 4.5 && s.pressure < 9.0
    }

    fn light_register(s: &VoiceSource, hz: f64) -> f64 {
        let high = smoothstep(135.0, 275.0, hz);
        let soft = smoothstep(4.5, 6.5, s.pressure) * smoothstep(9.0, 6.5, s.pressure);
        high * soft * clamp(s.lungs, 0.0, 1.0)
    }

    fn scored_breath(b: &[Blended; N_CONTROL]) -> f64 {
        let breath = b[ControlKey::BREATH.index()];
        js_min(1.0, breath.value * js_min(1.0, breath.weight))
    }

    /// At low pressure a short note may end before the glottis has
    /// finished changing pitch. Coordinate the two drives in one tick.
    pub fn connect(&mut self, b: &mut [Blended; N_CONTROL], s: &VoiceSource, pedal: f64, auto_glide: bool) {
        if !self.scored_pitch || !Self::can_lighten(s) || b[ControlKey::CLOSURE.index()].value > 0.0 {
            return;
        }
        let breath = Self::scored_breath(b);
        if breath <= pedal {
            return;
        }
        let support = smoothstep(0.0, 0.45, s.lung_support) * smoothstep(breath, 0.0, pedal);
        let carry = Self::light_register(s, b[ControlKey::F0.index()].value) * support;
        if self.other_opening > 0.0 {
            // The six-unit command saturates the two-unit opening for
            // most of the closing ramp. At low pressure the folds then
            // take several more cycles to start. Begin adducting during
            // the ramp, after the requested hold, only for this stop.
            if let Some(stop) = self.stop_return && carry > 0.0 {
                stop.adduct(&mut b[ControlKey::ABDUCTION.index()], carry * clamp(s.natural, 0.0, 1.0));
            }
            return;
        }
        let pitch = &mut b[ControlKey::F0.index()];
        self.carry = carry;
        if auto_glide && pitch.weight > 0.0 && let Handoff::Pair(transfer) = self.handoff {
            pitch.value += self.carry * clamp(s.natural, 0.0, 1.0) * transfer / pitch.weight;
        }
    }

    /// Wait for real cycles, including on a pickup too short for the
    /// held-note pitch preparation. Neither the microphone nor a room
    /// reflection can advance this handoff. Pressure bands are model choices.
    pub fn sense_breath(&mut self, b: &[Blended; N_CONTROL], s: &VoiceSource, pedal: f64, tissue: &TissueState, start: u32) {
        if !self.scored_pitch || self.release > 0.0 || self.other_opening > 0.0 || b[ControlKey::CLOSURE.index()].value > 0.0
            || !Self::can_lighten(s)
        {
            return;
        }
        let score = Self::scored_breath(b);
        let cycles = tissue.cycles.wrapping_sub(start) as f64;
        if score <= pedal || cycles <= 1.0 {
            return;
        }
        let light = Self::light_register(s, b[ControlKey::F0.index()].value);
        let motion = smoothstep(1.0, 5.0, cycles) * clamp(tissue.voicing, 0.0, 1.0);
        let pickup = light * motion * smoothstep(0.0, 0.18, score - pedal);
        self.pickup = pickup * clamp(s.lung_support, 0.0, 1.0) * clamp(s.natural, 0.0, 1.0);
        self.settled = pickup * smoothstep(8.0, 22.0, cycles);
    }

    /// A quicker approach to the same pressure target, then yield the
    /// extra pressure and some of the closing effort as vibration settles.
    pub fn take_up(&self, age: f64) -> f64 {
        1.0 + 1.75 * self.pickup * smoothstep(0.140, 0.070, age)
    }

    pub fn closure_relief(&self, s: &VoiceSource, stretch: f64, breath: f64, age: f64) -> f64 {
        if self.settled == 0.0 || age >= 0.420 {
            return 0.0;
        }
        let below = smoothstep(0.0, 0.06, 1.0 - breath) * smoothstep(0.50, 0.78, breath);
        let arrival = smoothstep(0.075, 0.205, age) * smoothstep(0.420, 0.230, age);
        0.60 * smoothstep(135.0, 275.0, stretch) * self.settled * (below * arrival) * clamp(s.lung_support, 0.0, 1.0)
    }

    /// A smaller effective moving mass at the upper margin. The
    /// anatomical setting and the mass of the lower edge stay fixed.
    pub fn upper_unloading(&self, s: &VoiceSource, stretch: f64, breath: f64, age: f64) -> f64 {
        if self.settled == 0.0 {
            return 0.0;
        }
        // Use F0 times relative fold length. Short folds reach this
        // regime at higher pitches than long ones.
        let head = smoothstep(255.0, 350.0, stretch);
        let supported = clamp(s.natural, 0.0, 1.0) * clamp(s.lung_support, 0.0, 1.0);
        0.18 * self.settled * supported * head * smoothstep(0.25, 0.72, breath) * smoothstep(0.075, 0.205, age)
    }

    /// Breath multiplier and fraction of the scored glottal opening.
    pub fn coordinate(&self, b: &[Blended; N_CONTROL], source: &VoiceSource, age: f64, natural: f64) -> (f64, f64) {
        let requested = b[ControlKey::BREATH.index()].value;
        if requested <= 0.0 {
            return (requested, 1.0);
        }
        let mut breath = requested;
        if b[ControlKey::F0.index()].weight > 0.0 {
            // Take up the slack in a supported sung attack before the
            // pressure falls very far below the sustained note.
            let arrive = smoothstep(0.075, 0.205, age) * smoothstep(0.420, 0.230, age);
            let dip = smoothstep(0.50, 0.78, requested) * js_max(0.0, 1.0 - requested);
            breath += 0.42 * natural * clamp(source.lung_support, 0.0, 1.0) * arrive * dip * (1.0 - self.settled);
        }
        if self.support > 0.0 {
            breath *= 1.0 + self.support * smoothstep(14.0, 8.0, source.pressure * requested);
        }
        // Let pressure fall as the folds part. A consonant at full
        // strength (weight 2) needs all its air and its own opening.
        if self.release > 0.0 && b[ControlKey::ABDUCTION.index()].weight > 0.0 {
            let share = natural * (1.0 - smoothstep(0.0, 2.0, self.other_opening));
            // Share the same release curve between the lungs and glottis.
            // A quiet vowel holds on longer but reaches the same endpoint.
            let follow = 1.0 - self.carry * (1.0 - self.release);
            breath *= 1.0 - 0.95 * share * (sqrt(self.release) * follow);
            return (breath, 1.0 - share * (1.0 - self.release * follow));
        }
        (breath, 1.0)
    }
}

fn vowel_weights(b: &[Blended; N_CONTROL]) -> (f64, f64) {
    use ArticKey::*;
    // Two overlapping vowels increase all six weights together. A
    // consonant takes over selected articulators. Yield to the latter.
    let mut common = b[Jaw.index()].weight;
    let mut strongest = common;
    for key in [TbX, TbY, LipAp, Root, Larynx] {
        let w = b[key.index()].weight;
        common = js_min(common, w);
        strongest = js_max(strongest, w);
    }
    (common, strongest)
}

/// A sung swell changes the vowel target. Use the planned breath multiplier,
/// before the gate, lung depletion, pressure ripple and individual fold cycles.
/// The articulators then supply their own inertia and enforce their normal limits.
pub(super) fn shape_swell(b: &mut [Blended; N_CONTROL], natural: f64) {
    use ArticKey::*;
    let br = b[ControlKey::BREATH.index()];
    if br.weight <= 0.0 || br.value <= 0.0 || br.value == 1.0 || b[ControlKey::F0.index()].weight <= 0.0 {
        return;
    }
    let (common, strongest) = vowel_weights(b);
    let vowel = js_min(js_min(br.weight, common), 1.0 - (strongest - common));
    if vowel <= 0.0 || b[LipAp.index()].value <= 0.0 {
        return;
    }
    // Template cm per unit breath multiplier. Rounded lips and close
    // vowels have less room. The jaw already carries the tongue body.
    let drive = natural * vowel * clamp(br.value - 1.0, -0.30, 0.30);
    let lips = smoothstep(0.0, 0.7, b[LipAp.index()].value);
    let jaw = smoothstep(0.0, 0.65, b[Jaw.index()].value);
    b[LipAp.index()].value += 0.17 * drive * lips;
    b[Jaw.index()].value += 0.10 * drive * jaw;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::control::score::Targets;
    use crate::voice::human_voice::DEFAULT_SOURCE;

    fn posture(score: &GestureScore, t: f64) -> (SingingPosture, Blended) {
        let mut b = [Blended::default(); N_CONTROL];
        let mut p = SingingPosture::default();
        score.blend_with(t, &mut b, 0.0, |g, a| p.add(g, a, 1.0, t));
        (p, b[ControlKey::ABDUCTION.index()])
    }

    fn pitch(duration: f64) -> Gesture {
        let f0 = Targets::default().with(ControlKey::F0, 220.0);
        Gesture::new(0.0, duration, 0.03, 0.03, 6.0, f0).label("pitch")
    }

    #[test]
    fn a_shortened_release_after_t_is_not_a_new_release_on_the_preceding_vowel() {
        use crate::phonetics::sing::{SongOptions, SungNote, plan_song};
        use crate::phonetics::{Segment, Syllable};

        let vowel = Syllable { nucleus: Segment::new("a"), ..Default::default() };
        let mut first = vowel.clone();
        first.phrase_end = true;
        let mut stop = Segment::new("t");
        stop.dur = Some(0.030);
        first.coda.push(stop);
        let notes = [
            SungNote { midi: 60., beats: 0.5, syl: first },
            SungNote { midi: 60., beats: 0.5, syl: vowel },
        ];
        let opts = SongOptions { bpm: 60., t0: 0.3, catch_breath: 1. / 12., ..Default::default() };
        let plan = plan_song(&notes, &opts);
        let mut score = GestureScore::new();
        score.add_all(&plan.gestures);
        let g = plan.gestures.iter().find(|g| g.label_str() == EXHALE_LABEL).unwrap();
        // The planner already took 30 ms out of the hold. This now
        // looks like a full opening after the preceding voiced segment.
        assert!((g.t0 - 0.685).abs() < 1e-6 && (g.t1 - 0.740).abs() < 1e-6, "{g:?}");
        let mut p = SingingPosture::default();
        let a = PhraseRelease::default().weight(&score, &mut p, g, 1., 1., 0.70);
        assert_eq!(a, 1.);
    }

    #[test]
    fn only_another_sung_segment_can_cut_a_planned_release_short() {
        let mut score = GestureScore::new();
        let air = Targets::default().with(ControlKey::ABDUCTION, 0.22);
        let g = Gesture::new(1.06, 1.10, 0.15, 0.06, 2.0, air).label(EXHALE_LABEL);
        let t = 1.07;
        let at = |s: &GestureScore, g: &Gesture| {
            let mut p = SingingPosture::default();
            let a = PhraseRelease::default().weight(s, &mut p, g, activation(g, t), 1., t);
            (a * g.strength, p.release)
        };
        let mut later = pitch(1.5);
        later.t0 = 1.14;
        let mut speech = pitch(1.8);
        speech.t0 = 1.01;
        speech.strength = 1.;
        score.add_all(&[later.tag(1.), speech, pitch(1.0)]);
        assert_eq!(at(&score, &g), (2., 1.));
        // The nearest new onset wins, even when it arrives last.
        let mut closer = later;
        closer.t0 = 1.09;
        score.add_all(&[later, closer]);
        let mut fitted = g;
        assert!(fit_exhale(&mut fitted, closer.t0));
        let a = activation(&fitted, t);
        assert_eq!(at(&score, &g), (a * fitted.strength, a));
        assert_eq!(at(&score, &g.tag(2.)), (2., 1.));
        // A planner-shortened hold can have a full 60 ms closing
        // ramp. Don't mistake the end of an earlier segment for its own.
        let mut inside = g;
        assert!(fit_exhale(&mut inside, 1.14));
        score.add(pitch(0.98));
        assert_eq!(at(&score, &inside), (2., 1.));
    }

    fn supported() -> VoiceSource {
        VoiceSource { natural: 1.0, tissue: 1.0, lungs: 1.0, lung_support: 0.85, ..DEFAULT_SOURCE }
    }

    fn opening(hz: f64, rise: f64, fall: f64, at: f64) -> Gesture {
        let target = Targets::default().with(ControlKey::F0, hz);
        Gesture::new(at, at, rise, fall, 6.0, target).label("intonation")
    }

    fn stop_opening(t: f64, gestures: &[Gesture]) -> (f64, f64) {
        let source = VoiceSource { pressure: 6.5, ..supported() };
        let mut score = GestureScore::new();
        let f0 = Targets::default().with(ControlKey::F0, 440.0);
        score.add(Gesture::new(0.0, 0.2, 0.03, 0.03, 6.0, f0).label("pitch"));
        score.add_all(gestures);
        let mut b = [Blended::default(); N_CONTROL];
        let mut p = SingingPosture::default();
        score.blend_with(t, &mut b, 0.0, |g, a| p.add(g, a, 1.0, t));
        b[ControlKey::BREATH.index()] = Blended { weight: 2.0, value: 1.0, ..Default::default() };
        let area = |air: Blended| air.value * js_min(1.0, 0.5 * air.weight);
        let before = area(b[ControlKey::ABDUCTION.index()]);
        p.connect(&mut b, &source, 0.0, true);
        (before, area(b[ControlKey::ABDUCTION.index()]))
    }

    #[test]
    fn a_returning_stop_respects_the_hold_and_other_full_openings() {
        let spread = Targets::default().with(ControlKey::ABDUCTION, 0.36);
        let stop = |fall| Gesture::new(0.0, 0.05, 0.035, fall, 6.0, spread).label("aspiration");
        let at = |t, gestures: &[Gesture]| {
            let (before, after) = stop_opening(t, gestures);
            after - before
        };
        let full = stop(0.045);
        assert_eq!(at(0.05, &[full]), 0.0);
        assert!(at(0.07, &[full]) < 0.0);
        assert_eq!(at(0.07, &[full.tag(2.0)]), 0.0);
        assert_eq!(at(0.07, &[full, full.label("h")]), 0.0);
        assert_eq!(at(0.06, &[stop(0.02)]), 0.0);
    }

    #[test]
    fn a_faint_next_consonant_cannot_reopen_a_returning_stop_in_one_tick() {
        let spread = |amount| Targets::default().with(ControlKey::ABDUCTION, amount);
        let stop = Gesture::new(0.0, 0.05, 0.035, 0.045, 6.0, spread(0.36)).label("aspiration");
        let h = Gesture::new(0.1001, 0.15, 0.03, 0.035, 5.0, spread(0.33)).label("h");
        let at = |t, pair: [Gesture; 2]| stop_opening(t, &pair).1;
        // The second command begins between control ticks. Releasing
        // the entire correction here used to jump straight back to 0.36.
        let before = at(52.0 / 750.0, [stop, h]);
        let after = at(53.0 / 750.0, [stop, h]);
        eprintln!("stop into h {before:.6} -> {after:.6}");
        assert!(before < 0.03 && (after - before).abs() < 0.02);
        assert!((at(0.110, [stop, h]) - 0.33).abs() < 1e-12);
        // The next opening retains its own area even while small.
        let closed = Gesture::new(0.1001, 0.15, 0.03, 0.035, 5.0, spread(0.0)).label("h");
        let t = 0.076;
        let a = activation(&stop, t) * stop.strength;
        let b = activation(&h, t) * h.strength;
        let change = at(t, [stop, h]) - at(t, [stop, closed]);
        assert!((change - 0.33 * b / (a + b)).abs() < 1e-12);
        assert_eq!(at(t, [stop, h]), at(t, [h, stop]));
        let later = Gesture { t1: 0.066, ..stop };
        assert_eq!(at(0.086, [stop, later]), at(0.086, [later, stop]));
    }

    #[test]
    fn quiet_portamento_only_redistributes_two_adjacent_pitch_ramps() {
        let note = |start, hz| {
            let f0 = Targets::default().with(ControlKey::F0, hz);
            Gesture::new(start, start + 0.15, 0.04, 0.04, 6.0, f0).label("pitch")
        };
        let (low, high) = (note(0.0, 300.0), note(0.156, 540.0));
        let source = VoiceSource { pressure: 6.5, ..supported() };
        let shift = |notes: &[Gesture], source: VoiceSource, pedal, auto| {
            let mut score = GestureScore::new();
            for &g in notes { score.add(g); }
            let mut b = [Blended::default(); N_CONTROL];
            let mut p = SingingPosture::default();
            score.blend_with(0.153, &mut b, 0.0, |g, a| p.add(g, a, 1.0, 0.153));
            b[ControlKey::BREATH.index()] = Blended { weight: 2.0, value: 0.9, ..Default::default() };
            let before = b[ControlKey::F0.index()];
            p.connect(&mut b, &source, pedal, auto);
            let after = b[ControlKey::F0.index()];
            assert_eq!(before.weight, after.weight);
            assert_eq!(before.speed, after.speed);
            after.value - before.value
        };
        let pair = [low, high];
        let up = shift(&pair, source, 0.0, true);
        assert!(up > 0.0 && up < 120.0);
        assert_eq!(up, shift(&[high, low], source, 0.0, true));
        assert_eq!(shift(&pair, source, 0.0, false), 0.0);
        assert_eq!(shift(&pair, source, 1.0, true), 0.0);
        assert_eq!(shift(&pair, source, 0.9, true), 0.0);
        assert_eq!(shift(&pair, VoiceSource { pressure: 9.0, ..source }, 0.0, true), 0.0);
        for untouched in [
            vec![low, high.tag(1.0)], vec![low, high, high], vec![low, high, low.tag(2.0)],
            vec![low, note(0.14, 540.0)], vec![low, note(0.156, 310.0)],
        ] {
            assert_eq!(shift(&untouched, source, 0.0, true), 0.0);
        }
    }

    #[test]
    fn a_quiet_pickup_follows_the_folds_and_leaves_a_consonant_alone() {
        let start = u32::MAX - 3;
        let source = VoiceSource { pressure: 6.5, ..supported() };
        let mut b = [Blended::default(); N_CONTROL];
        b[ControlKey::BREATH.index()] = Blended { weight: 2.0, value: 0.85, ..Default::default() };
        b[ControlKey::F0.index()] = Blended { weight: 6.0, value: 360.0, ..Default::default() };
        let sense = |mut p: SingingPosture, blend: &[Blended; N_CONTROL], n, voicing| {
            let tissue = TissueState { cycles: start.wrapping_add(n), voicing, ..Default::default() };
            p.sense_breath(blend, &source, 0.0, &tissue, start);
            p
        };
        let sung = || SingingPosture { scored_pitch: true, ..Default::default() };
        assert_eq!(sense(sung(), &b, 1, 1.0).take_up(0.05), 1.0);
        assert_eq!(sense(sung(), &b, 25, 0.0).take_up(0.05), 1.0);
        let first = sense(sung(), &b, 5, 1.0);
        assert!(first.take_up(0.05) > 2.0);
        assert_eq!(first.take_up(0.15), 1.0);
        assert_eq!(first.closure_relief(&source, 360.0, 0.85, 0.2), 0.0);
        let steady = sense(sung(), &b, 25, 1.0);
        let relief = |q: &SingingPosture| q.closure_relief(&source, 360.0, 0.85, 0.2);
        assert!((0.4..0.6).contains(&relief(&steady)));
        assert_eq!(steady.closure_relief(&source, 360.0, 1.0, 0.2), 0.0);
        assert_eq!(steady.closure_relief(&source, 360.0, 0.85, 0.42), 0.0);
        assert_eq!(steady.coordinate(&b, &source, 0.2, 1.0).0, 0.85);
        assert!(first.coordinate(&b, &source, 0.2, 1.0).0 > 0.85);
        for other in [SingingPosture::default(), SingingPosture { release: 0.1, ..sung() },
                      SingingPosture { other_opening: 1.0, ..sung() }] {
            assert_eq!(relief(&sense(other, &b, 25, 1.0)), 0.0);
        }
        b[ControlKey::CLOSURE.index()].value = 0.1;
        assert_eq!(relief(&sense(sung(), &b, 25, 1.0)), 0.0);
    }

    #[test]
    fn an_opening_waits_for_working_cycles_and_preserves_the_sign_of_the_approach() {
        for (hz, sign) in [(212.0, -1.0), (220.0, 0.0), (228.0, 1.0)] {
            let mut score = GestureScore::new();
            score.add(pitch(1.5));
            score.add(opening(hz, ENTRY_INTONATION.0, ENTRY_INTONATION.1, 0.0));
            let mut m = FoldPreparation::default();
            let mut tissue = TissueState { cycles: u32::MAX - 3, ..Default::default() };
            let mut tick = |k: usize, state: &TissueState| {
                let t = k as f64 / 1000.0;
                m.step(&posture(&score, t).0, &supported(), state, t + 0.04, 0.001)
            };
            assert_eq!(tick(0, &tissue), 1.0, "the plan already supplies the peak");
            // Silence and seven cycles, including a wrapping counter.
            for k in 1..145 { tick(k, &tissue); }
            tissue.cycles = tissue.cycles.wrapping_add(7);
            tissue.voicing = 1.0;
            for k in 145..220 { tick(k, &tissue); }
            let before = tick(220, &tissue);
            assert!((before - 1.0).abs() <= 0.046);
            if sign == 0.0 {
                assert_eq!(before, 1.0);
            } else {
                assert!(sign * (before - 1.0) > 0.03);
            }
            tissue.cycles += 1;
            for k in 221..348 { tick(k, &tissue); }
            assert!((tick(348, &tissue) - 1.0).abs() < 0.01);
            assert_eq!(tick(381, &tissue), 1.0);
            assert!(!m.active());
        }
    }

    #[test]
    fn a_late_first_cycle_delays_abdominal_relaxation_but_never_extends_the_opening() {
        let mut score = GestureScore::new();
        score.add(pitch(1.5));
        score.add(opening(212.0, ENTRY_INTONATION.0, ENTRY_INTONATION.1, 0.0));
        let air = Targets::default().with(ControlKey::BREATH, 1.2);
        score.add(Gesture::new(0.0, 1.5, 0.02, 0.02, 3.0, air).label("breath"));

        // Same vowel, breath and elapsed time. Start voicing early,
        // late, or never reach eight cycles.
        let play = |until: u32, first: u32| {
            let mut m = FoldPreparation::default();
            let mut tissue = TissueState::default();
            let mut saved = None;
            let mut effort = 0.0;
            for k in 0..=until {
                let t = k as f64 * 0.001;
                let p = posture(&score, t).0;
                if k >= first {
                    tissue.voicing = 1.0;
                    tissue.cycles = 1 + (k - first) / 5;
                }
                let age = t + 0.04;
                m.step(&p, &supported(), &tissue, age, 0.001);
                effort = p.abdominal_drive(&score, &mut saved, 1.0, age, &m);
            }
            effort
        };
        let early = play(260, 5);
        let late = play(260, 120);
        assert!(early > 0.0 && late > early, "early {early}, late {late}");
        assert_eq!(late, play(260, 230));
        assert_eq!(play(381, 230), 0.0);
        assert_eq!(play(381, 500), 0.0);
    }

    #[test]
    fn a_connected_pitch_bump_does_not_restart_the_attack() {
        let mut score = GestureScore::new();
        score.add(pitch(0.24));
        let mut next = pitch(0.9);
        next.t0 += 0.256;
        next.t1 += 0.256;
        score.add(next);
        // Joined step, then the longer bump used across a consonant.
        score.add(opening(235.0, 0.039, 0.070, 0.246));
        score.add(opening(230.0, 0.060, 0.075, 0.302));
        let mut m = FoldPreparation::default();
        for k in 0..380 {
            let t = k as f64 / 1000.0;
            let step = m.step(&posture(&score, t).0, &supported(), &TissueState::default(), t + 0.04, 0.001);
            assert_eq!(step, 1.0);
            assert!(!m.active());
        }
    }

    #[test]
    fn a_mechanical_entry_needs_a_known_duration_and_a_supported_breath() {
        for g in [pitch(0.24), pitch(1.0).tag(2.0), pitch(1.0)] {
            let mut score = GestureScore::new();
            score.add(g);
            score.add(opening(210.0, ENTRY_INTONATION.0, ENTRY_INTONATION.1, 0.0));
            let p = posture(&score, 0.04).0;
            for s in [
                VoiceSource { lungs: 0.0, ..supported() },
                VoiceSource { lung_support: 0.0, ..supported() },
                VoiceSource { voiced: false, ..supported() },
                VoiceSource { pressure: 0.0, ..supported() },
                supported(),
            ] {
                let mut m = FoldPreparation::default();
                let _ = m.step(&p, &s, &TissueState::default(), 0.08, 0.001);
                assert_eq!(m.active(), g.tag.is_none() && g.t1 == 1.0 && s == supported());
            }
        }
    }

    #[test]
    fn only_the_planned_swell_counts_even_after_a_knot_is_pruned() {
        let mut score = GestureScore::new();
        score.add(pitch(2.0));
        let air = |level| Targets::default().with(ControlKey::BREATH, level);
        score.add(Gesture::new(0.9, 1.1, 0.02, 0.02, 3.0, air(1.1)).label("breath"));
        score.add(Gesture::new(0.0, 2.0, 0.03, 0.03, 6.0, air(2.5)).label("breath").tag(3.0));
        let mut saved = None;
        assert_eq!(posture(&score, 0.09).0.hold, 0.0);
        let before = posture(&score, 0.4).0;
        assert!((before.prepare(&score, &mut saved, 8.0, 3.0) - 0.8).abs() < 1e-12);
        assert_eq!(before.prepare(&score, &mut saved, 20.0, 3.0), 1.5);
        score.prune(1.25);
        assert_eq!(PreparedBreath::read(&score, 1.0).above_rest, 0.0);
        let after = posture(&score, 1.4).0;
        assert!((after.prepare(&score, &mut saved, 8.0, 3.0) - 0.8).abs() < 1e-12);
        assert_eq!(posture(&score, 1.9).0.hold, 0.0);
    }

    #[test]
    fn only_the_oral_voiced_fricative_can_use_the_posterior_opening() {
        let check = |label: &str, tagged: bool| {
            let mut score = GestureScore::new();
            let note = pitch(1.2);
            score.add(if tagged { note.tag(1.0) } else { note });
            for (name, opening) in [(label, 0.12), ("h", 0.08)] {
                let target = Targets::default().with(ControlKey::ABDUCTION, opening);
                score.add(Gesture::new(0.1, 0.4, 0.03, 0.03, 3.0, target).label(name));
            }
            let (p, ab) = posture(&score, 0.27);
            p.fricative_gap(ab, ab.value, 1.0)
        };
        assert!((check(VOICED_FRICATION_LABEL, false) - 0.03).abs() < 1e-12);
        assert_eq!(check("ɦ", false), 0.0);
        assert_eq!(check(VOICED_FRICATION_LABEL, true), 0.0);
    }

    #[test]
    fn soft_contrasts_are_signed_and_only_the_open_vowels_share_moves() {
        use ArticKey::*;
        let mut rest = [Blended::default(); N_CONTROL];
        for key in [Jaw, TbX, TbY, LipAp, Root, Larynx] {
            rest[key.index()].weight = 1.0;
        }
        rest[Jaw.index()].value = 1.4;
        rest[LipAp.index()].value = 1.6;
        rest[ControlKey::BREATH.index()] = Blended { value: 1.0, weight: 1.0, speed: 1.0 };
        let at = |profile, pressure, amount, open_a, mut b: [Blended; N_CONTROL]| {
            let posture = SingingPosture { scored_pitch: true, open_a, ..Default::default() };
            posture.forte(&mut b, pressure, 1., VowelDynamics { amount, profile });
            [LipAp, Jaw, Larynx].map(|k| b[k.index()].value - rest[k.index()].value)
        };
        for p in VowelProfile::ALL {
            assert_eq!(at(p, 9., 1., 1., rest), [0.; 3]);
            for pressure in [6.5, 12.] {
                let plain = at(p, pressure, 0., 1., rest);
                let full = at(p, pressure, 1., 1., rest);
                assert_eq!(at(p, pressure, 1., 0., rest), plain);
                let mixed = at(p, pressure, 1., 0.5, rest);
                assert_eq!(mixed, at(p, pressure, 0.5, 1., rest));
                for i in 0..3 {
                    assert!((mixed[i] - (plain[i] + full[i]) * 0.5).abs() < 1e-12);
                }
                let mut consonant = rest;
                consonant[Root.index()].weight = 2.;
                assert_eq!(at(p, pressure, 1., 1., consonant), [0.; 3]);
            }
            assert_eq!(at(p, 12., 1., 1., rest), at(p, 22., 1., 1., rest));
            assert_eq!(at(p, 6.5, 1., 1., rest), at(p, 2., 1., 1., rest));
        }
        let soft = at(VowelProfile::Tenor, 6.5, 1., 1., rest);
        assert!(soft[0] > 0. && soft[1] > 0. && soft[2] < 0.);
        let soft = at(VowelProfile::Mezzo, 6.5, 1., 1., rest);
        assert!(soft[0] < 0. && soft[1] < 0. && soft[2] > 0.);
    }

    #[test]
    fn only_a_loud_scored_open_vowel_moves_for_forte() {
        use ArticKey::*;
        let mut b = [Blended::default(); N_CONTROL];
        for key in [Jaw, TbX, TbY, LipAp, Root, Larynx] {
            b[key.index()].weight = 1.0;
        }
        b[Jaw.index()].value = 1.0;
        b[LipAp.index()].value = 1.2;
        b[ControlKey::BREATH.index()] = Blended { value: 1.0, weight: 1.0, speed: 1.0 };
        let posture = SingingPosture { scored_pitch: true, ..Default::default() };
        let values = |b: &[Blended; N_CONTROL]| [Jaw, LipAp, Root, Larynx].map(|k| b[k.index()].value);
        let idle = values(&b);
        SingingPosture::default().forte(&mut b, 12.0, 1.0, VowelDynamics::default());
        posture.forte(&mut b, 6.5, 1.0, VowelDynamics::default());
        posture.forte(&mut b, 9.0, 1.0, VowelDynamics::default());
        posture.forte(&mut b, 12.0, 0.0, VowelDynamics::default());
        assert_eq!(values(&b), idle);
        let mut consonant = b;
        consonant[Root.index()].weight = 2.0;
        posture.forte(&mut consonant, 12.0, 1.0, VowelDynamics::default());
        assert_eq!(values(&consonant), idle);
        let mut stop = b;
        stop[LipAp.index()].value = 0.0;
        let closure = values(&stop);
        posture.forte(&mut stop, 12.0, 1.0, VowelDynamics::default());
        assert_eq!(values(&stop), closure);
        let mut middle = b;
        let mut peak = b;
        posture.forte(&mut middle, 10.5, 1.0, VowelDynamics::default());
        posture.forte(&mut peak, 22.0, 1.0, VowelDynamics::default());
        posture.forte(&mut b, 12.0, 1.0, VowelDynamics::default());
        assert_eq!(values(&b), values(&peak));
        for (i, loud) in values(&b).into_iter().enumerate() {
            let direction = if i == 3 { -1.0 } else { 1.0 };
            assert!((loud - idle[i]) * direction > 0.0);
            assert!((values(&middle)[i] - 0.5 * (idle[i] + loud)).abs() < 1e-12);
        }
    }

    #[test]
    fn a_long_release_yields_to_the_next_consonant() {
        let at = |ramp: f64, consonant: f64, pressure: f64| {
            let mut score = GestureScore::new();
            let air = Targets::default().with(ControlKey::BREATH, pressure);
            score.add(Gesture::new(0.0, 1.0, 0.01, 0.01, 1.0, air));
            let exhale = Targets::default().with(ControlKey::ABDUCTION, 0.22);
            score.add(Gesture::new(0.2, 0.30, ramp, 0.06, 2.0, exhale).label(EXHALE_LABEL));
            if consonant > 0.0 {
                let h = Targets::default().with(ControlKey::ABDUCTION, 0.18);
                score.add(Gesture::new(0.0, 1.0, 0.01, 0.01, consonant, h).label("h"));
            }
            let mut blend = [Blended::default(); N_CONTROL];
            let mut p = SingingPosture::default();
            score.blend_with(0.2 - 0.5 * ramp, &mut blend, 0.0, |g, a| p.add(g, a, 1.0, 0.2 - 0.5 * ramp));
            p.coordinate(&blend, &DEFAULT_SOURCE, 0.6, 1.0)
        };
        let (p, a) = at(0.15, 0.0, 1.0);
        assert!((p - (1.0 - 0.95 * sqrt(0.5))).abs() < 1e-12);
        assert!((a - 0.5).abs() < 1e-12);
        let (p1, a1) = at(0.15, 1.0, 1.0);
        assert!(p < p1 && p1 < 1.0 && a < a1 && a1 < 1.0);
        assert_eq!(at(0.15, 2.0, 1.0), (1.0, 1.0));
        assert_eq!(at(0.03, 0.0, 1.0), (1.0, 1.0));
        assert_eq!(at(0.09, 0.0, -1.0), (-1.0, 1.0));
    }
}
