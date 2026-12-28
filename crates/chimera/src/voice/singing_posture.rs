//! Coordination of pressure and articulation with the mechanical folds.
//! Score times and the caller's gesture targets stay unchanged.
use super::human_voice::VoiceSource;
use crate::anatomy::human::{ArticKey, JAW_MAX, tongue_body_in_head, tongue_body_in_jaw};
use crate::control::score::{Blended, ControlKey, Gesture, GestureScore, N_CONTROL, activation};
use crate::math::{clamp, js_max, js_min, smoothstep, sqrt};
use crate::phonetics::planner::{EXHALE_LABEL, LIGHT_TAP_SPEED, VOICED_FRICATION_LABEL};

/// The breath the singer prepared for this vowel. Sample its planned
/// strength once, before it peaks. A knot may leave the score while
/// the note is still sounding.
#[derive(Clone, Copy, Debug)]
pub(super) struct PreparedBreath {
    middle: f64,
    above_rest: f64,
}

impl PreparedBreath {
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

#[derive(Default)]
pub(super) struct SingingPosture {
    pub(super) scored_pitch: bool,
    voiced_air: f64,
    close_front: f64,
    mid_front: f64,
    close_back: f64,
    mid_back: f64,
    palatal: f64,
    release: f64,
    other_opening: f64,
    support: f64,
    pub(super) hold: f64,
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
        let breath = match *saved {
            Some(b) if b.middle == self.middle => b,
            _ => PreparedBreath::read(score, self.middle),
        };
        *saved = Some(breath);
        self.hold * js_min(limit * 0.5, pressure * breath.above_rest)
    }

    pub fn add(&mut self, g: &Gesture, activation: f64, natural: f64, t: f64) -> f64 {
        let note = g.strength >= 6.0 && g.tag.is_none() && g.targets.has(ControlKey::F0) && g.label_str() == "pitch";
        self.scored_pitch |= note;
        let duration = g.t1 - g.t0;
        if duration > 0.38 && note {
            let arrive = smoothstep(0.100, 0.250, t - g.t0);
            let release = smoothstep(0.150, 0.375, g.t1 - t);
            let w = activation * smoothstep(0.38, 0.70, duration) * arrive * release;
            if w > self.hold {
                self.hold = w;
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
            }
        }
        if g.targets.get(ArticKey::Jaw).is_some() {
            let weight = activation * g.strength;
            match g.label_str() {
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

    /// Approximate the singer's posture at a loud setting in template cm.
    /// Use the intended driving pressure, independent of the instantaneous
    /// pressure oscillations and the planned swell. The jaw carries the
    /// tongue, while the root and larynx move with the available aperture.
    pub fn forte(&self, b: &mut [Blended; N_CONTROL], pressure: f64, natural: f64) {
        use ArticKey::*;
        if !self.scored_pitch || pressure <= 9.0 {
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
        b[LipAp.index()].value += 0.26 * drive * lips;
        b[Jaw.index()].value = clamp(b[Jaw.index()].value + 0.16 * drive * jaw, 0.0, JAW_MAX);
        b[Root.index()].value += 0.11 * drive * jaw;
        b[Larynx.index()].value -= 0.10 * drive * jaw;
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
            breath += 0.42 * natural * clamp(source.lung_support, 0.0, 1.0) * arrive * dip;
        }
        if self.support > 0.0 {
            breath *= 1.0 + self.support * smoothstep(14.0, 8.0, source.pressure * requested);
        }
        // Let pressure fall as the folds part. A consonant at full
        // strength (weight 2) needs all its air and its own opening.
        if self.release > 0.0 && b[ControlKey::ABDUCTION.index()].weight > 0.0 {
            let share = natural * (1.0 - smoothstep(0.0, 2.0, self.other_opening));
            breath *= 1.0 - 0.95 * share * sqrt(self.release);
            return (breath, 1.0 - share * (1.0 - self.release));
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
        SingingPosture::default().forte(&mut b, 12.0, 1.0);
        posture.forte(&mut b, 6.5, 1.0);
        posture.forte(&mut b, 9.0, 1.0);
        posture.forte(&mut b, 12.0, 0.0);
        assert_eq!(values(&b), idle);
        let mut consonant = b;
        consonant[Root.index()].weight = 2.0;
        posture.forte(&mut consonant, 12.0, 1.0);
        assert_eq!(values(&consonant), idle);
        let mut stop = b;
        stop[LipAp.index()].value = 0.0;
        let closure = values(&stop);
        posture.forte(&mut stop, 12.0, 1.0);
        assert_eq!(values(&stop), closure);
        let mut middle = b;
        let mut peak = b;
        posture.forte(&mut middle, 10.5, 1.0);
        posture.forte(&mut peak, 22.0, 1.0);
        posture.forte(&mut b, 12.0, 1.0);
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
