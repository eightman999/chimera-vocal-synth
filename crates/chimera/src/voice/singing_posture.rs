//! Coordination of pressure and articulation with the mechanical folds.
//! Score times and the caller's gesture targets stay unchanged.
use super::human_voice::VoiceSource;
use crate::anatomy::human::{ArticKey, JAW_MAX, tongue_body_in_head, tongue_body_in_jaw};
use crate::control::score::{Blended, ControlKey, Gesture, N_CONTROL};
use crate::math::{clamp, js_max, js_min, smoothstep, sqrt};
use crate::phonetics::planner::{EXHALE_LABEL, LIGHT_TAP_SPEED};

#[derive(Default)]
pub(super) struct SingingPosture {
    close_front: f64,
    mid_front: f64,
    close_back: f64,
    mid_back: f64,
    palatal: f64,
    release: f64,
    other_opening: f64,
    support: f64,
}

impl SingingPosture {
    pub fn add(&mut self, g: &Gesture, activation: f64, natural: f64) -> f64 {
        if g.targets.get(ControlKey::ABDUCTION).is_some() {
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
    use crate::control::score::{GestureScore, Targets};
    use crate::voice::human_voice::DEFAULT_SOURCE;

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
            score.blend_with(0.2 - 0.5 * ramp, &mut blend, |g, a| p.add(g, a, 1.0));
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
