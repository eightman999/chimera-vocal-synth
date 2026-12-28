//! Parametric vocal-fold source: generates the glottal *area* waveform, which drives the
//! interactive glottal port of the airway network. Flow is computed by the network
//! (Bernoulli + inertance), so pulse skewing, F1 ripple and devoicing under oral closure
//! emerge from the physics.
//!
//! For the default prescribed pulse, voicing is gated physiologically:
//!  - transglottal pressure must exceed the phonation threshold (≈2–3 cmH₂O),
//!  - wide abduction (voiceless consonants, /h/) stops vibration.
//! The optional mechanical pair uses the same airway. Pressure acts on
//! the tissue, whose motion determines the area and the measured pitch.

use crate::math::{Drift, PI, Rng, TAU, clamp, cos, exp, js_max, js_min, lerp, pow, sin, smoothstep, sqrt};
use crate::physics::CM_H2O;
use super::tissue::{Folds, Material, Motor, TissueState};
use super::ventricular::VentricularFolds;

#[derive(Clone, Copy, Debug)]
pub struct GlottisParams {
    /// fundamental frequency (Hz)
    pub f0: f64,
    /// peak vibratory area (cm²) at full effort
    pub amplitude: f64,
    /// abduction: static opening between the vocal processes (cm²)
    pub abduction: f64,
    /// Part of that area behind the moving tissue in the mechanical pair (cm²).
    pub posterior: f64,
    /// posterior chink leakage (cm²), always open
    pub chink: f64,
    /// how much of the chink (cm²) the natural folds close when driven ([`CLOSING_EFFORT`])
    pub closed_gap: f64,
    /// Recruitment of the contacting edges, separate from the residual area.
    pub contact_strength: f64,
    /// Convert a physical abduction in cm² back to its reference-size posture.
    pub inverse_area_scale: f64,
    /// 0..1: how thick the folds are, a woman's to a man's: how firmly the natural ones shut ([`THICK_FIRM`])
    pub thick: f64,
    /// Relative vertical depth traversed by the mucosal wave.
    pub thickness: f64,
    /// open quotient 0..1
    pub open_quotient: f64,
    /// how much of the cycle folds held apart lose of their closed phase, per cm² of abduction
    pub open_with_abduction: f64,
    /// fraction of the open phase spent opening (0.5 symmetric, larger = faster closing)
    pub skew: f64,
    /// 0 = smooth (raised-cosine) closure, 1 = abrupt slope at closure
    pub closure_sharpness: f64,
    /// vocal effort 0..1 (scales amplitude; pressed voice lowers OQ)
    pub effort: f64,
    /// cycle-to-cycle period perturbation (fraction, e.g. 0.006)
    pub jitter: f64,
    /// cycle-to-cycle amplitude perturbation (fraction, e.g. 0.04)
    pub shimmer: f64,
    /// vibrato depth (cents) and rate (Hz)
    pub vibrato_depth: f64,
    pub vibrato_rate: f64,
    /// slow random pitch drift (cents)
    pub drift: f64,
    /// vocal fry 0..1: low-frequency double-pulsing with short open phase
    pub fry: f64,
    /// diplophonia / period doubling 0..1 (alternating amplitude & period)
    pub diplophonia: f64,
    /// extra glottal closure force 0..1 (glottal stop / ejective: holds the folds shut)
    pub closure: f64,
    /// bifurcation 0..1: a logistic map drives per-cycle period and amplitude. Rising values walk
    /// through period doubling (subharmonics, ~0.3), period four (~0.55) into deterministic chaos (>0.62).
    pub chaos: f64,
    /// vocal register 0..1 on top of the rest: 0 chest (modal, nothing changes), 1 head
    /// (falsetto-like; see [`register_shape`]). The source is parametric, so register is a mapping
    /// of the pulse, not a change in how the folds vibrate.
    pub register: f64,
    /// the body's part in the vibrato 0..1 (`VoiceSource::vibrato_pulse`; 0, the default, is the
    /// plain sine on f0): the folds' tension follows the vibrato's phase ([`VIB_OQ`], [`VIB_SOFT`]),
    /// its extent wanders from cycle to cycle ([`VIB_EXTENT_SD`]) and its rate a little more than
    /// the drift alone moves it ([`VIB_RATE_WANDER`]). The lung pressure's part is the voice's
    /// (it reads [`ParametricGlottis::vibrato_swing`]).
    pub vibrato_pulse: f64,
    /// 0..1: mix in a pressure-coupled mucosal wave, correlated changes of adduction,
    /// and variation of the breath and vibrato. At zero the original pulse is unchanged.
    pub natural: f64,
    /// 0..1: narrow the false folds. With mechanical phonation their
    /// motion depends on the air stream. The pulse source prescribes it.
    pub growl: f64,
    /// 0..1: how hoarse the folds are now: they shake from cycle to cycle, every other one weaker when it is bad
    /// ([`HOARSE_JITTER`] and after); the leak that goes with it is in `chink`. 0 changes nothing
    pub hoarse: f64,
    /// -1 lax .. 1 pressed, on top of the rest: a voice past the top of its range or under its bottom. 0 changes nothing
    pub press: f64,
}

pub const DEFAULT_GLOTTIS: GlottisParams = GlottisParams {
    f0: 110.0,
    amplitude: 0.16,
    abduction: 0.0,
    posterior: 0.0,
    chink: 0.006,
    closed_gap: 0.0,
    contact_strength: 0.0,
    inverse_area_scale: 1.0,
    thick: 1.0,
    thickness: 1.0,
    open_quotient: 0.62,
    open_with_abduction: 0.0,
    skew: 0.62,
    closure_sharpness: 0.6,
    effort: 0.7,
    jitter: 0.004,
    shimmer: 0.03,
    vibrato_depth: 0.0,
    vibrato_rate: 6.0,
    drift: 6.0,
    fry: 0.0,
    diplophonia: 0.0,
    closure: 0.0,
    chaos: 0.0,
    register: 0.0,
    vibrato_pulse: 0.0,
    natural: 0.0,
    growl: 0.0,
    hoarse: 0.0,
    press: 0.0,
};

// ---- natural voice closure & organic micro-variation (`GlottisParams::natural`)
/// Reference return-phase quotient Ra = Ta / T0 (Fant 1995, modal Ra ≈ 0.015–0.030).
/// Clamp the reference time to 40–180 µs, then allow for the delay between the
/// two sections of the opening and for local changes in register and effort.
pub const NAT_RETURN_RA: f64 = 0.018;
/// The effort over which the natural folds close their posterior gap: closure grows with loudness, and
/// half of the women closed completely when loud (Södersten, Hertegård & Hammarberg 1995, J Voice 9,
/// 182). The range is a design value: a quiet voice leaks, one at the default pressure doesn't.
pub const CLOSING_EFFORT: (f64, f64) = (0.15, 0.5);
/// The natural folds by their thickness (`thick`), fitted to 20 singers' spectra (hill-climb log, "twenty
/// singers"): one source for both sexes left him 7-13 dB short at 2-3 kHz. A woman's thin folds touch softly at
/// any effort: the share of the closure's sharpness they keep, and the skew they lose. A man's thick ones,
/// driven, shut from the bottom up, firm and early: what they add to the sharpness and the skew.
/// Both fade toward the head register, which softens the folds itself. Hers were refitted to her first harmonic
/// (nine women's scales, A3-E4: 7-9 dB over the second; ours had 1, a man's folds in a woman's throat).
const THIN_SOFT: (f64, f64) = (0.5, 0.08);
const THICK_FIRM: (f64, f64) = (0.47, 0.065);
/// The open quotient added once the folds are driven: a woman's (the leak had held up her first harmonic) and a man's.
const SHUT_OPEN_PHASE: (f64, f64) = (0.16, -0.08);
/// Maximum delay between anterior and posterior closure, in cycles.
const CONTACT_LAG: f64 = 0.055;
/// Additional slow 1/f pitch drift (cents) at `natural` 1.
pub const NAT_DRIFT_CENTS: f64 = 7.0;
/// Additional rate wander at `natural` 1. In a sustained tone
/// (VocalSet long tones) the period varies less than the extent.
/// The score still shapes how the vibrato builds and speeds up.
pub const NAT_VIB_RATE_WANDER: f64 = 0.06;
/// Cycle-to-cycle extent SD (AR(1)).
pub const NAT_VIB_EXTENT_SD: f64 = 0.15;
pub const NAT_VIB_EXTENT_CORR: f64 = 0.55;
pub const NAT_VIB_EXTENT_MAX: f64 = 0.55;

// ---- the vibrato's pulse (`GlottisParams::vibrato_pulse`)
// A vibrato is not only the pitch: the cricothyroid stretches the folds at the top of each wave
// (thinner, longer open, softer closing) and the breathing muscles pulse with it, and no singer's
// wave is perfectly regular (Prame 1994: extent and rate vary from cycle to cycle). Every number
// here is scaled by the pulse (0..1) and by the vibrato's depth over [`VIB_REF_CENTS`], so no
// vibrato is no change. Measured (tests/sung_vibrato.rs), male A3 /a/, vibrato 50, pulse 1 with
// the lungs' ±5 % ([`crate::voice::human_voice::VIB_LUNG`]): the level's swing per vibrato cycle
// 3.80 → 4.64 dB (the brief asked +0.5-1.5 dB; the first guesses below landed there and were
// kept), the extent 45-55 cents about 49.6 from cycle to cycle, the mean pitch +0.05 cents, the
// mean rate 5.94 Hz (cycles 5.3-6.4 Hz against 5.6-6.3 without the pulse).

/// The depth (cents) at which the pulse's swing is ±1 (at most twice that).
pub const VIB_REF_CENTS: f64 = 50.0;
/// Open quotient added at the top of the wave (taken away at the bottom) at pulse 1, ±50 cents.
pub const VIB_OQ: f64 = 0.03;
/// Share of the closure's sharpness taken away at the top of the wave (given at the bottom).
pub const VIB_SOFT: f64 = 0.15;
/// The vibrato's rate wanders with the slow drift by this much more than its 4 % at pulse 1.
pub const VIB_RATE_WANDER: f64 = 0.035;
/// Standard deviation of the wave's extent from cycle to cycle at pulse 1 (a share of the depth);
/// it moves with a correlation of [`VIB_EXTENT_CORR`] from one cycle to the next and never past
/// [`VIB_EXTENT_MAX`].
pub const VIB_EXTENT_SD: f64 = 0.05;
pub const VIB_EXTENT_CORR: f64 = 0.5;
pub const VIB_EXTENT_MAX: f64 = 0.12;

// ---- hoarseness and strain (`GlottisParams::hoarse`, `press`)
/// What a wholly hoarse voice adds to the jitter and the shimmer (a healthy voice has 0.5-1 % and is heard as rough
/// from about 2 % and 1 dB), and to the doubling of the period, from half-way on.
const HOARSE_JITTER: f64 = 0.032;
const HOARSE_SHIMMER: f64 = 0.5;
const HOARSE_DOUBLE: f64 = 0.7;
/// What pressing takes from the open quotient and adds to the skew. Design values.
const PRESS_OQ: f64 = 0.10;
const PRESS_SKEW: f64 = 0.04;

// ---- register: chest (0) to head (1)
// Head voice and falsetto have a longer open phase, a more gradual closure, a more symmetric pulse
// and a smaller vibrating amplitude than chest voice at the same pitch (Henrich 2006; Sundberg,
// "The Science of the Singing Voice"). Tuned by measurement (tests/sung_register.rs), adult male
// E4 /a/, register 1 against 0, the limiter out of the way: level −5.6 dB, the 2-5 kHz harmonics
// against those under 1 kHz −11.9 dB, voicing 1.00, f0 on the note, the noise measure ×1.45.
// The first guesses (+0.2 open quotient, closure 85 % softer, skew 60 % of the way to symmetric,
// a fifth more chink) took the level −7.9 and that band −16 dB, the noise ×1.8; the sweep across
// the passaggio then had steps of up to 4.4 dB in level the chest sweep didn't.

/// Open quotient added at register 1.
pub const REGISTER_OQ: f64 = 0.15;
/// Share of the closure's sharpness taken away at register 1.
pub const REGISTER_SOFT: f64 = 0.7;
/// Share of the way the pulse's skew goes to symmetric (0.5) at register 1.
pub const REGISTER_SYMMETRY: f64 = 0.3;
/// Share of the vibrating amplitude taken away at register 1.
pub const REGISTER_AMPLITUDE: f64 = 0.35;
/// Share of the posterior chink added at register 1 (a slight extra leak, not a breathy voice).
pub const REGISTER_CHINK: f64 = 0.2;

/// The pulse's open quotient, skew, closure sharpness and the amplitude and chink factors at
/// `register` (0..1) from the chest voice's: at 0 they are the chest voice's.
#[inline]
pub fn register_shape(r: f64, oq: f64, skew: f64, sharp: f64) -> (f64, f64, f64, f64, f64) {
    (oq + REGISTER_OQ * r, skew + (0.5 - skew) * REGISTER_SYMMETRY * r, sharp * (1.0 - REGISTER_SOFT * r), 1.0 - REGISTER_AMPLITUDE * r, 1.0 + REGISTER_CHINK * r)
}

#[derive(Clone, Debug)]
pub struct ParametricGlottis {
    pub fs: f64,
    pub params: GlottisParams,
    pub(crate) pressure_stretch: f64,
    folds: Folds,
    ventricular: VentricularFolds,
    pub(crate) ventricular_rest: f64,
    previous_area: f64,
    bridge: f64,
    phase: f64,
    cycle_amp: f64,
    cycle_period_scale: f64,
    cycle_index: u64,
    chaos_x: f64,
    vib_phase: f64,
    rng: Rng,
    drift: Drift,
    drift_value: f64,
    reflex: StretchReflex,
    reflex_relax: f64,
    reflex_step: f64,
    drift_counter: i32,
    pitch_factor: f64,
    /// the vibrato's extent deviation this cycle (pulse 1), and the generator of the next
    vib_extent: f64,
    vib_rng: Rng,
    /// the vibrato's signed swing −1..1 (×2 at most) at its depth, for the pulse's tension and breath
    vib_swing: f64,
    // natural-voice physical closure & mucosal-wave micro-variation state (unused when natural == 0)
    pulse_sm: f64,
    mix: f64,
    cover: Cover,
    growl: Growl,
    adduction: Drift,
    contact: f64,
    recruited: f64,
    spread: f64,
    contact_coef: f64,
    recruitment_coef: f64,
    spread_coef: f64,
    nat_rng: Rng,
    nat_vib_drift: Drift,
    nat_vib_rate_val: f64,
    nat_vib_ext: f64,
    nat_amp_ar: f64,
    nat_oq_ar: f64,
    nat_skew_ar: f64,
    nat_ta_ar: f64,
    /// smoothed voicing gate 0..1 (telemetry)
    pub voicing: f64,
    voicing_sm: f64,
    /// smoothed transglottal pressure (dyn/cm²)
    dp_sm: f64,
    dp_coef: f64,
    voice_coef: f64,
    /// last area (telemetry)
    pub area: f64,
    /// instantaneous f0 actually used (telemetry)
    pub f0_now: f64,
    /// phonation threshold pressure (dyn/cm²)
    pub threshold: f64,
    // per-sample smoothing of control-rate parameters (steps in the glottal area at high airflow
    // radiate as clicks, because the output is the derivative of flow)
    static_sm: f64,
    closure_sm: f64,
    amp_sm: f64,
    sm_coef: f64,
}

/// Delayed negative feedback on small perturbations in fold stretch
/// (Titze et al., 2002, PMID 12051447). The delay and time constant are
/// model settings. The loop has gain < 1 and no independent oscillator.
#[derive(Clone, Debug, Default)]
struct StretchReflex {
    history: [f64; 32],
    pos: usize,
    phase: f64,
    tone: f64,
}

impl StretchReflex {
    // 32 uniformly spaced samples of 74 ms of muscle tone, regardless
    // of internal audio rate. The pitch controller runs every 32 frames.
    fn respond(&mut self, drive: f64, relax: f64, step: f64) -> f64 {
        let past = lerp(self.history[self.pos], self.history[(self.pos + 1) % 32], self.phase);
        let goal = drive - 0.9 * past;
        self.tone += relax * (goal - self.tone);
        crate::airway::network::tiny(&mut self.tone);
        self.phase += step;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
            self.history[self.pos] = clamp(self.tone, -3.5, 3.5);
            self.pos = (self.pos + 1) % 32;
        }
        goal
    }
}

impl ParametricGlottis {
    pub fn new(fs: f64) -> Self {
        Self::with_take(fs, 0)
    }

    pub(crate) fn with_take(fs: f64, take: u32) -> Self {
        let seed = |id| crate::math::take_seed(id, take);
        // Even a perfectly steady unison should not begin in phase. Keep these
        // draws separate from the cycle perturbations and the vibrato's extent.
        let phase = |id| if take == 0 { 0.0 } else { Rng::new(seed(id)).next() };
        ParametricGlottis {
            fs,
            params: DEFAULT_GLOTTIS,
            folds: Folds::default(),
            ventricular: VentricularFolds::default(),
            ventricular_rest: 0.95,
            previous_area: 0.0,
            bridge: 0.0,
            phase: phase(7001),
            cycle_amp: 1.0,
            cycle_period_scale: 1.0,
            cycle_index: 0,
            chaos_x: 0.37,
            vib_phase: phase(7019),
            rng: Rng::new(seed(777)),
            drift: Drift::new(fs / 32.0, 0.3, seed(4242)),
            drift_value: 0.0,
            pressure_stretch: 0.0,
            reflex: StretchReflex::default(),
            reflex_relax: 1.0 - exp(-32.0 / (0.023 * fs)),
            reflex_step: js_min(1.0, (1024.0 / 0.074) / fs),
            drift_counter: 0,
            pitch_factor: 1.0,
            vib_extent: 0.0,
            vib_rng: Rng::new(seed(5113)),
            vib_swing: 0.0,
            pulse_sm: 0.0,
            mix: 0.0,
            cover: Cover::default(),
            growl: Growl::new(seed(3301)),
            adduction: Drift::new(fs / 32.0, 0.85, seed(8111)),
            contact: 0.0,
            recruited: 0.0,
            spread: 0.0,
            contact_coef: 1.0 - exp(-32.0 / (0.045 * fs)),
            recruitment_coef: 1.0 - exp(-32.0 / (0.075 * fs)),
            spread_coef: 1.0 - exp(-32.0 / (0.080 * fs)),
            nat_rng: Rng::new(seed(9187)),
            nat_vib_drift: Drift::new(fs / 32.0, 0.55, seed(7331)),
            nat_vib_rate_val: 0.0,
            nat_vib_ext: 0.0,
            nat_amp_ar: 0.0,
            nat_oq_ar: 0.0,
            nat_skew_ar: 0.0,
            nat_ta_ar: 0.0,
            voicing: 0.0,
            voicing_sm: 0.0,
            dp_sm: 0.0,
            dp_coef: 1.0 - exp(-TAU * 30.0 / fs),
            voice_coef: 1.0 - exp(-TAU * 25.0 / fs),
            area: 0.0,
            f0_now: 110.0,
            threshold: 2.5 * CM_H2O,
            static_sm: 0.0,
            closure_sm: 0.0,
            amp_sm: 0.0,
            sm_coef: 1.0 - exp(-1.0 / (0.004 * fs)),
        }
    }

    /// A mode change bridges from the last constant aperture. Only one
    /// model is running at a time. Reapplying controls never restarts it.
    pub(crate) fn set_tissue(&mut self, enabled: bool, length: f64, scale: f64, material: Material) {
        if self.folds.active != enabled {
            self.ventricular = VentricularFolds::default();
            self.recruited = 0.0;
            self.reflex = StretchReflex::default();
            self.previous_area = self.area;
            self.bridge = if self.area != 0.0 { 1.0 } else { 0.0 };
            self.phase = 0.0;
            self.cycle_period_scale = 1.0;
            self.cycle_amp = 1.0;
            self.f0_now = 0.0;
            self.voicing = 0.0;
            self.cover = Cover::default();
            self.pulse_sm = 0.0;
            self.voicing_sm = 0.0;
        }
        self.folds.set(enabled, length, scale, material);
    }

    pub fn tissue_state(&self) -> &TissueState {
        &self.folds.state
    }

    /// Area of the ventricular slit (cm²) while the mechanical growl is engaged.
    pub fn ventricular_area(&self) -> Option<f64> {
        self.ventricular.active().then_some(self.ventricular.area)
    }

    #[inline]
    pub(crate) fn port_load(&self, entrance: f64) -> crate::airway::network::PortLoad {
        self.ventricular.port_load(self.area, entrance)
    }

    /// Air displaced into the trachea and pharynx by the last tissue step.
    #[inline]
    pub(crate) fn wall_flow(&self) -> Option<[f64; 2]> {
        self.folds.active.then_some(self.folds.wall_flow)
    }

    /// Reset phase etc.
    pub fn reset(&mut self) {
        self.folds.reset();
        self.ventricular = VentricularFolds::default();
        self.bridge = 0.0;
        if self.folds.active {
            self.f0_now = 0.0;
            self.voicing = 0.0;
            self.cycle_period_scale = 1.0;
            self.cycle_amp = 1.0;
        }
        self.phase = 0.0;
        self.voicing_sm = 0.0;
        self.dp_sm = 0.0;
        self.pulse_sm = 0.0;
        self.mix = 0.0;
        self.cover = Cover::default();
        self.contact = 0.0;
        self.recruited = 0.0;
        self.reflex = StretchReflex::default();
        self.spread = 0.0;
    }

    /// Advance one sample. `dp` is the instantaneous transglottal pressure (p_sub − p_supra).
    /// Returns the glottal area (cm²).
    #[inline]
    pub fn next(&mut self, dp: f64) -> f64 {
        self.next_loaded(dp, 0.0, CM_H2O, 0.0)
    }

    #[inline]
    pub(crate) fn next_loaded(&mut self, dp: f64, supra: f64, lung: f64, flow: f64) -> f64 {
        let mut a = self.area_step(dp, supra, lung, flow);
        if self.bridge > 0.0 {
            a += self.bridge * (self.previous_area - a);
            self.bridge = js_max(0.0, self.bridge - 250.0 / self.fs);
        }
        self.area = a;
        a
    }

    #[inline]
    fn area_step(&mut self, dp: f64, supra: f64, lung: f64, flow: f64) -> f64 {
        let mut p = self.params;
        // a head register reshapes the pulse on top of the rest (skipped in chest voice, so that
        // voice is exactly what it was)
        if p.register > 0.0 {
            let (oq, skew, sharp, amp, chink) = register_shape(p.register, p.open_quotient, p.skew, p.closure_sharpness);
            (p.open_quotient, p.skew, p.closure_sharpness) = (oq, skew, sharp);
            p.amplitude *= amp;
            p.chink *= chink;
        }
        if p.hoarse > 0.0 {
            p.jitter += HOARSE_JITTER * p.hoarse;
            p.shimmer += HOARSE_SHIMMER * p.hoarse;
            p.diplophonia += HOARSE_DOUBLE * js_max(0.0, p.hoarse - 0.5);
        }
        if p.press != 0.0 {
            p.open_quotient -= PRESS_OQ * p.press;
            p.skew += PRESS_SKEW * p.press;
        }
        self.dp_sm += self.dp_coef * (dp - self.dp_sm);

        // drift and vibrato evaluated at a decimated rate (pitch modulation is slow)
        let target = clamp(p.natural, 0.0, 1.0);
        if self.mix != target {
            // A change of singer mid-cycle must not step the glottal area.
            self.mix += self.sm_coef * (target - self.mix);
            if (target - self.mix).abs() < 1e-8 {
                self.mix = target;
                if target == 0.0 {
                    self.pulse_sm = 0.0;
                    self.cover = Cover::default();
                    self.contact = 0.0;
                    self.recruited = 0.0;
                    self.reflex = StretchReflex::default();
                    self.spread = 0.0;
                }
            }
        }
        let nat = self.mix;
        self.drift_counter -= 1;
        if self.drift_counter <= 0 {
            self.drift_counter = 32;
            self.drift_value = self.drift.step();
            if nat > 0.0 {
                // Adduction changes over many cycles, independently of pitch. Smooth the
                // motor drive at muscle scale so it cannot step the area at control rate.
                // Recruit contact most readily around a neutral setting. Near
                // full compression or release there is less length left to
                // engage or let go. Keep the same ±2 excursion. Local
                // contact responds before the lengthwise lag settles.
                let target_contact = 4.0 * smoothstep(-2.0, 2.0, self.adduction.step()) - 2.0;
                self.contact += self.contact_coef * (target_contact - self.contact);
                if self.folds.active {
                    self.recruited += self.recruitment_coef * (self.contact - self.recruited);
                }
                // Under compression a longer stretch of the folds closes
                // together (Orlikoff et al., PMCID PMC3508318). The lag in
                // cycles and its slower adjustment are model estimates.
                let lag = CONTACT_LAG * smoothstep(-0.06, 0.09, 0.05 - self.compression(&p));
                self.spread += self.spread_coef * (lag - self.spread);
                self.nat_vib_rate_val = self.nat_vib_drift.step();
                self.natural_vibrato(&p, nat);
            } else if p.vibrato_pulse > 0.0 {
                self.pulse_vibrato(&p);
            } else {
                self.vib_phase += ((p.vibrato_rate * 32.0) / self.fs) * (1.0 + 0.04 * self.drift_value);
                if self.vib_phase > 1.0 {
                    self.vib_phase -= 1.0;
                }
                let cents = p.vibrato_depth * sin(TAU * self.vib_phase) + p.drift * self.drift_value;
                self.pitch_factor = pow(2.0, cents / 1200.0);
                self.vib_swing = 0.0;
            }
        }
        if nat > 0.0 {
            // Approach the midline more closely as the adductors engage. The
            // residual posterior gap still leaks during the contact phase.
            let release = clamp(0.55 - 0.4 * self.contact - (p.effort - 0.5), 0.0, 1.0);
            // A larger excursion of the free edge can coexist with a
            // posterior leak. Opening the gap alone made the source faint.
            let driven = smoothstep(CLOSING_EFFORT.0, CLOSING_EFFORT.1, p.effort);
            p.chink = js_max(0.0, p.chink - p.closed_gap * nat * driven) * (1.0 + nat * (0.12 + release));
            if p.contact_strength > 0.0 {
                // Fading to a soft voice used to switch all three terms off
                // in one step when the last bit of posterior closure went.
                let contact = nat * p.contact_strength;
                let chest = contact * js_max(0.0, 1.0 - p.register);
                let (soft, firm) = (chest * (1.0 - p.thick), chest * driven * p.thick);
                p.closure_sharpness = js_min(1.0, p.closure_sharpness * lerp(1.0, THIN_SOFT.0, soft) + THICK_FIRM.0 * firm);
                p.skew += THICK_FIRM.1 * firm - THIN_SOFT.1 * soft;
                p.open_quotient += lerp(SHUT_OPEN_PHASE.0, SHUT_OPEN_PHASE.1, p.thick) * contact * driven;
            }
            p.amplitude *= 1.0 + 0.20 * nat;
        }
        let mut f0 = p.f0 * self.pitch_factor;
        // fry pulls the rate down toward ~45 Hz
        if p.fry > 0.0 {
            f0 = f0 * (1.0 - p.fry) + js_min(f0, 48.0) * p.fry;
        }
        if self.folds.active {
            // The same breathing, register, adduction and vibrato commands
            // control a different instrument. No area clock or voicing gate.
            let cycles = self.folds.state.cycles;
            // A larger fraction of the vibrating tissue participates in
            // changes of muscle tone when a thick edge closes in chest.
            let active = (0.85 + 1.85 * p.thick) * (1.0 - 0.55 * p.register);
            let recruitment = nat * p.thick * (1.0 - p.register) * self.recruited;
            let motor = Motor {
                // A silent closure still moves tissue. Couple both force and
                // displaced volume only when a breath is present. Fade below
                // 0.1 cm H₂O, well below the onset of sustained vibration.
                engagement: smoothstep(0.0, 0.1 * CM_H2O, lung.abs()),
                hz: f0 * (1.0 + 0.010 * recruitment),
                recruitment,
                compression: nat * self.compression(&p),
                spread: self.spread / CONTACT_LAG,
                period_scale: self.cycle_period_scale,
                loss_scale: clamp(1.0 - active * (self.cycle_amp - 1.0), 0.70, 1.50),
            };
            p.open_quotient += VIB_OQ * p.vibrato_pulse * self.vib_swing;
            let a = if let Some(load) = self.ventricular.advance(&p, 1.0 / self.fs, dp, flow, motor.engagement, self.ventricular_rest) {
                // The true folds now open into the intermediate pressure.
                // Keep tracking their cycles independently of the upper pair.
                let opening = self.folds.step(&p, self.fs, dp - load.drop, supra + load.drop, motor);
                load.couple(&mut self.folds.wall_flow);
                opening
            } else {
                self.folds.step(&p, self.fs, dp, supra, motor)
            };
            self.f0_now = self.folds.state.hz;
            self.voicing = self.folds.state.voicing;
            self.phase = self.folds.phase();
            if cycles != self.folds.state.cycles {
                self.cycle_index += 1;
                let alt = if self.cycle_index & 1 == 1 { 1.0 } else { -1.0 };
                self.cycle_period_scale = clamp(1.0 + p.jitter * self.rng.gauss() + p.diplophonia * 0.08 * alt, 0.65, 1.45);
                // In this source shimmer varies the resistance to motion.
                // Keep its memory in seconds, independent of the note.
                let r = nat * exp(-1.0 / (0.020 * self.f0_now));
                let change = r * (self.cycle_amp - 1.0) + sqrt(1.0 - r * r) * p.shimmer * self.rng.gauss();
                self.cycle_amp = 1.0 + clamp(change, -0.5, 0.5);
            }
            return a;
        }
        self.f0_now = f0;

        // voicing gate: pressure above threshold, adduction sufficient, not forcibly closed
        let pressure_gate = smoothstep(self.threshold * 0.8, self.threshold * 1.6, self.dp_sm);
        // Resting angle, not absolute area, determines how easily the
        // edges meet (Zhang 2016, JASA 139). Keep the actual area for flow.
        let abduction = (self.static_sm - p.chink) * lerp(1.0, p.inverse_area_scale, nat);
        let adduct_gate = 1.0 - smoothstep(0.08, 0.22, abduction);
        let target = pressure_gate * adduct_gate * (1.0 - self.closure_sm);
        self.voicing_sm += self.voice_coef * (target - self.voicing_sm);
        self.voicing = self.voicing_sm;

        // phase advance with per-cycle perturbations, at most half a cycle a sample (a plugin's bends
        // can ask for more than the rate): a cycle is paid back one a sample, so a faster phase ran
        // up a debt that kept the folds silent long after the pitch came down
        self.phase += js_min((f0 / self.fs) / self.cycle_period_scale, 0.5);
        if self.phase >= 1.0 {
            self.phase -= 1.0;
            self.cycle_index += 1;
            if p.growl > 0.0 {
                self.growl.cycle(f0);
            }
            let alt = if self.cycle_index & 1 == 1 { 1.0 } else { -1.0 };
            let mut chaos_p = 0.0;
            let mut chaos_a = 0.0;
            if p.chaos > 0.0 {
                let r = 2.9 + 1.1 * js_min(1.0, p.chaos);
                self.chaos_x = r * self.chaos_x * (1.0 - self.chaos_x);
                if !(self.chaos_x > 0.0 && self.chaos_x < 1.0) {
                    self.chaos_x = 0.37;
                }
                let dev = self.chaos_x - 0.5;
                chaos_p = 0.45 * p.chaos * dev;
                chaos_a = 1.1 * p.chaos * dev;
            }
            self.cycle_period_scale = 1.0 + p.jitter * self.rng.gauss() + p.diplophonia * 0.08 * alt + chaos_p;
            self.cycle_period_scale = clamp(self.cycle_period_scale, 0.55, 1.8);
            if nat > 0.0 {
                // Correlated physiological shimmer & mucosal-wave closure micro-variation:
                // real voices have less harsh white cycle-to-cycle shimmer and more smooth
                // AR(1) drift in amplitude, open quotient, closing skew and return time.
                let r_a = 0.84;
                self.nat_amp_ar = clamp(r_a * self.nat_amp_ar + sqrt(1.0 - r_a * r_a) * 0.0075 * self.nat_rng.gauss(), -0.09, 0.09);
                let r_s = 0.72;
                self.nat_oq_ar = clamp(r_s * self.nat_oq_ar + sqrt(1.0 - r_s * r_s) * 0.0012 * self.nat_rng.gauss(), -0.02, 0.02);
                self.nat_skew_ar = clamp(r_s * self.nat_skew_ar + sqrt(1.0 - r_s * r_s) * 0.0018 * self.nat_rng.gauss(), -0.03, 0.03);
                let r_t = 0.45;
                self.nat_ta_ar = clamp(r_t * self.nat_ta_ar + sqrt(1.0 - r_t * r_t) * 0.048 * self.nat_rng.gauss(), -0.35, 0.45);
                let white_sh = p.shimmer * (1.0 - 0.55 * nat);
                self.cycle_amp = js_max(0.12, 1.0 + white_sh * self.rng.gauss() + nat * self.nat_amp_ar - p.diplophonia * 0.35 * (if alt > 0.0 { 1.0 } else { 0.0 }) + chaos_a);
            } else {
                self.cycle_amp = js_max(0.12, 1.0 + p.shimmer * self.rng.gauss() - p.diplophonia * 0.35 * (if alt > 0.0 { 1.0 } else { 0.0 }) + chaos_a);
            }
        }

        // the vibrato's pulse: stretched folds at the top of the wave, a longer open phase and a
        // softer closure; the opposite at the bottom
        if self.vib_swing != 0.0 {
            let x = js_min(1.0, p.vibrato_pulse) * self.vib_swing;
            p.open_quotient += VIB_OQ * x;
            p.closure_sharpness = clamp(p.closure_sharpness * (1.0 - VIB_SOFT * x), 0.0, 1.0);
        }
        // pulse shape within the cycle
        let mut oq = clamp(p.open_quotient - 0.18 * (p.effort - 0.5), 0.25, 0.98);
        // the chink is left out: it's a gap behind folds that still meet
        oq = js_min(0.98, oq + p.open_with_abduction * js_max(0.0, abduction));
        if p.fry > 0.0 {
            oq = oq * (1.0 - p.fry) + 0.28 * p.fry;
        }
        let mut pulse = if nat > 0.0 {
            // The two margins change the effective opening as the tract loads the
            // folds. Only use the oscillating pressure here: the mean drives the gate.
            let load = self.cover.step(dp - self.dp_sm, f0 / self.fs);
            // Lengthwise contact shortens the *effective* open part compared
            // with a rectangular slit. Leave room for a softer opening at low
            // drive, with the edges meeting earlier as pressure builds.
            let pressed = self.compression(&p);
            let oq_n = clamp(oq + 0.10 - pressed + self.nat_oq_ar, 0.32, 0.94);
            let skew = p.skew + 0.36 * pressed + self.nat_skew_ar - 0.01;
            // Sustained adduction brings more of the length into contact
            // together. A lax or head-register setting retains a slow closure.
            // Local compression can change before both ends close in
            // unison. A lingering gap still softens the closing edge.
            let firm = clamp(0.55 + 1.5 * pressed + 3.0 * (0.5 * CONTACT_LAG - self.spread), 0.0, 0.95);
            let sharp = p.closure_sharpness + firm * (1.0 - p.closure_sharpness) * smoothstep(0.0, 0.20, p.closure_sharpness);
            let raw = CoverPulse::new(skew, p.register, sharp, load, p.thickness).area(self.phase, oq_n, self.spread);
            // A shorter local return time now that the two sections
            // explicitly account for part of the duration of contact.
            let ta_scale = clamp(1.0 + 0.4 * (oq_n - 0.58) + 0.35 * p.register - 0.25 * (p.effort - 0.65) + self.nat_ta_ar, 0.45, 2.2);
            let ta_base = clamp(NAT_RETURN_RA / js_max(f0, 60.0), 0.00004, 0.00018);
            let ta = 0.75 * ta_base * ta_scale;
            let c = 1.0 - exp(-1.0 / (ta * self.fs));
            self.pulse_sm += c * (raw - self.pulse_sm);
            if nat == 1.0 {
                self.pulse_sm
            } else {
                let old = shape(self.phase, oq, p.skew, p.closure_sharpness);
                old + nat * (self.pulse_sm - old)
            }
        } else {
            shape(self.phase, oq, p.skew, p.closure_sharpness)
        };
        if p.fry > 0.3 {
            // second, weaker pulse shortly after the first (double pulsing typical of fry)
            let ph2 = self.phase - 0.38;
            if ph2 > 0.0 {
                pulse += 0.55 * smoothstep(0.3, 0.8, p.fry) * shape(ph2, oq * 0.8, p.skew, p.closure_sharpness);
            }
        }
        let effort_scale = 0.45 + 0.75 * p.effort;
        let sc = self.sm_coef;
        self.amp_sm += sc * (p.amplitude * effort_scale - self.amp_sm);
        self.closure_sm += sc * (p.closure - self.closure_sm);
        self.static_sm += sc * (p.abduction + p.chink - self.static_sm);
        let vib = self.amp_sm * self.cycle_amp * self.voicing_sm * pulse;
        let statics = self.static_sm * (1.0 - 0.92 * self.closure_sm);
        let mut a = js_max(0.0, vib + statics);
        if p.growl > 0.0 {
            a = self.growl.choke(a, self.phase, p.growl * self.voicing_sm);
        }
        a
    }

    pub fn cycle_phase(&self) -> f64 {
        self.phase
    }

    /// In mixed voice keep more of the length in contact as the folds
    /// thin. Subtracting r(1−r) from the register's linear increment
    /// leaves r²: chest < mix < head in open time (PMID 33518476).
    /// The curve is a model choice. Its correction vanishes at both ends.
    fn compression(&self, p: &GlottisParams) -> f64 {
        let mixed = REGISTER_OQ * p.register * (1.0 - p.register);
        // Let contact drift move the open quotient by at most ten
        // points. At ±24 it nearly doubled the within-note variation
        // of the high harmonics on straight vowels (VocalSet).
        0.05 * self.contact + 0.20 * (p.effort - 0.5) + mixed
    }

    /// Smoothed source blend, for matching gain changes to changes of the pulse.
    pub fn natural_mix(&self) -> f64 {
        self.mix
    }

    /// The vibrato's signed swing now: its sine by this cycle's extent and by its depth over
    /// [`VIB_REF_CENTS`] (at most 2), in phase with f0. 0 without the pulse or without a vibrato.
    pub fn vibrato_swing(&self) -> f64 {
        self.vib_swing
    }

    /// The vibrato at control rate with the pulse on: the rate wanders more, the extent changes from
    /// cycle to cycle (at the wave's zero crossing, so each whole cycle keeps its mean on the note),
    /// and the swing the tension and the breath follow.
    fn pulse_vibrato(&mut self, p: &GlottisParams) {
        let pulse = js_min(1.0, p.vibrato_pulse);
        self.vib_phase += ((p.vibrato_rate * 32.0) / self.fs) * (1.0 + (0.04 + VIB_RATE_WANDER * pulse) * self.drift_value);
        if self.vib_phase > 1.0 {
            self.vib_phase -= 1.0;
            let c = VIB_EXTENT_CORR;
            let g = clamp(self.vib_rng.gauss(), -2.5, 2.5);
            self.vib_extent = clamp(c * self.vib_extent + sqrt(1.0 - c * c) * VIB_EXTENT_SD * g, -VIB_EXTENT_MAX, VIB_EXTENT_MAX);
        }
        let wave = sin(TAU * self.vib_phase) * (1.0 + pulse * self.vib_extent);
        let cents = p.vibrato_depth * wave + p.drift * self.drift_value;
        self.pitch_factor = pow(2.0, cents / 1200.0);
        self.vib_swing = wave * clamp(p.vibrato_depth / VIB_REF_CENTS, 0.0, 2.0);
    }

    /// Organic vibrato & pitch drift when `natural` > 0 (combines cleanly with `vibrato_pulse`).
    fn natural_vibrato(&mut self, p: &GlottisParams, nat: f64) {
        let pulse = js_min(1.0, p.vibrato_pulse);
        let rate_mod = 0.04 * self.drift_value + VIB_RATE_WANDER * pulse * self.drift_value + NAT_VIB_RATE_WANDER * nat * clamp(self.nat_vib_rate_val, -2.0, 2.0);
        self.vib_phase += ((p.vibrato_rate * 32.0) / self.fs) * clamp(1.0 + rate_mod, 0.55, 1.55);
        if self.vib_phase > 1.0 {
            self.vib_phase -= 1.0;
            let c = NAT_VIB_EXTENT_CORR;
            // The rate dial must not reorder the perturbations of the
            // glottal pulse, even when the vibrato is inaudible.
            let g = clamp(self.vib_rng.gauss(), -2.5, 2.5);
            self.nat_vib_ext = clamp(c * self.nat_vib_ext + sqrt(1.0 - c * c) * NAT_VIB_EXTENT_SD * g, -NAT_VIB_EXTENT_MAX, NAT_VIB_EXTENT_MAX);
        }
        let wave = sin(TAU * self.vib_phase) * (1.0 + nat * self.nat_vib_ext);
        let drift_cents = p.drift + NAT_DRIFT_CENTS * nat;
        let mut cents = p.vibrato_depth * wave + drift_cents * self.drift_value;
        if self.folds.active {
            // Longer contact recruits longitudinal tension (1% is
            // about 17.31 cents). Share a little motor noise with rate
            // wander in chest voice. Only *changes* caused by the reflex
            // feed back: drift, stretch and recruitment already act once.
            let bulk = p.thick * (1.0 - p.register);
            let wander = (6.0 * bulk) * self.nat_vib_rate_val;
            let motor = nat * (17.312 * bulk * self.recruited + wander);
            let drive = (drift_cents * self.drift_value + motor + self.pressure_stretch) / 12.0;
            let response = self.reflex.respond(drive, self.reflex_relax, self.reflex_step);
            cents += nat * (12.0 * (response - drive) + wander);
        }
        self.pitch_factor = pow(2.0, cents / 1200.0);
        self.vib_swing = if pulse > 0.0 { wave * clamp(p.vibrato_depth / VIB_REF_CENTS, 0.0, 2.0) } else { 0.0 };
    }

    /// How many of the smoothed values are denormal (for tests: none should be).
    pub fn denormal_states(&self) -> usize {
        self.folds.denormals() + self.ventricular.denormals() + [self.reflex.tone, self.dp_sm, self.voicing_sm, self.amp_sm, self.closure_sm, self.static_sm, self.pulse_sm, self.cover.x, self.cover.v, self.contact, self.recruited, self.spread]
            .iter().filter(|x| crate::airway::network::is_denormal(**x)).count()
    }

    /// Zero the smoothed values that have decayed to nothing (see `AirwayNetwork::flush_tiny`):
    /// with the breath off or the folds apart each of them heads for zero and would otherwise
    /// stall among the denormals. Called at control rate.
    pub fn flush_tiny(&mut self) {
        use crate::airway::network::tiny;
        self.folds.flush_tiny();
        self.ventricular.flush_tiny();
        tiny(&mut self.dp_sm);
        tiny(&mut self.voicing_sm);
        tiny(&mut self.amp_sm);
        tiny(&mut self.closure_sm);
        tiny(&mut self.static_sm);
        tiny(&mut self.pulse_sm);
        tiny(&mut self.cover.x);
        tiny(&mut self.cover.v);
        tiny(&mut self.contact);
        tiny(&mut self.recruited);
        tiny(&mut self.spread);
    }
}

/// Small-signal tissue motion superposed on the driven pitch (Titze 2008,
/// doi:10.1121/1.2832337). A damped cover mode driven by the return pressure
/// from both tubes. x is relative displacement, v is velocity per radian.
/// The mode ratio, damping and compliance are design estimates. Bound the
/// drive and the semi-implicit step even during a stop release or pitch bend.
#[derive(Clone, Copy, Debug, Default)]
struct Cover {
    x: f64,
    v: f64,
}

impl Cover {
    #[inline]
    fn step(&mut self, acoustic_dp: f64, cycles_per_sample: f64) -> f64 {
        let h = clamp(TAU * 1.6 * cycles_per_sample, 0.0, 0.4);
        let drive = clamp(acoustic_dp / (8.0 * CM_H2O), -1.0, 1.0);
        self.v += h * (drive - self.x - 0.8 * self.v);
        self.x += h * self.v;
        clamp(self.x, -1.0, 1.0)
    }
}

/// A second pair of folds above the voice. In a growl the aryepiglottic folds, in the deep
/// undertone voice the ventricular ones, vibrate at a half or a third of the voice's rate (Fuks,
/// Hammarberg & Sundberg 1998; Sakakibara et al. 2004), locked to it but never evenly. They are in
/// series with the glottis, so the two openings combine as two orifices do: 1/A² = 1/Ag² + 1/Av².
#[derive(Clone, Debug)]
struct Growl {
    /// the voice's cycles in this swing, and which one it is in
    every: u32,
    at: u32,
    /// how far this swing closes, relative to the average
    depth: f64,
    rng: Rng,
}

/// The gap between the false folds at rest (cm²), and the log of how far a full growl's swing closes
/// it: ln(0.04), to 0.02 cm².
const GROWL_OPEN: f64 = 0.5;
const GROWL_CLOSING: f64 = -3.218875824868201;
/// Above this pitch (Hz) they take a third of the voice's rate: tissue this heavy stays slow.
const GROWL_THIRD: f64 = 240.0;

impl Growl {
    fn new(seed: u32) -> Growl {
        Growl { every: 2, at: 0, depth: 1.0, rng: Rng::new(seed) }
    }

    /// The voice begins a new cycle.
    fn cycle(&mut self, f0: f64) {
        self.at += 1;
        if self.at >= self.every {
            self.at = 0;
            self.every = if f0 > GROWL_THIRD { 3 } else { 2 };
            self.depth = clamp(1.0 + 0.18 * self.rng.gauss(), 0.5, 1.3);
        }
    }

    #[inline]
    fn choke(&self, a: f64, phase: f64, amount: f64) -> f64 {
        // open at the swing's start and end, shut in its middle
        let swing = 0.5 - 0.5 * cos(TAU * (self.at as f64 + phase) / self.every as f64);
        let shut = clamp(amount * self.depth, 0.0, 1.0) * swing;
        // geometrically, so half a growl is already heard: the folds only choke the flow once the gap
        // is near the glottis's own
        let gap = GROWL_OPEN * exp(shut * GROWL_CLOSING);
        // eased in with the amount, so a growl turned up from nothing starts from the voice itself
        let through = a * gap / sqrt(a * a + gap * gap);
        a + js_min(1.0, 4.0 * amount) * (through - a)
    }
}

/// Both halves of the slit experience the same pressure and vertical
/// wave. Only their opening times and duration of contact differ.
struct CoverPulse {
    skew: f64,
    extent: f64,
    sharp: f64,
    load: f64,
    delta: f64,
}

impl CoverPulse {
    #[inline]
    fn new(skew: f64, register: f64, sharp: f64, load: f64, depth: f64) -> Self {
        Self {
            skew: clamp(4.0 * (skew - 0.5) + 0.18 * load, -0.85, 0.9),
            extent: 0.70 - 0.20 * sharp + 0.08 * register,
            sharp,
            load,
            // At a fixed wave speed the phase difference increases with depth.
            delta: PI * 0.15 * (1.0 - 0.45 * register) * depth,
        }
    }

    /// Two equal lengths of the vibrating slit share one period. The posterior
    /// half opens first and closes last. Preserve the mean local open quotient,
    /// and leave both sections closed before the next cycle begins.
    #[inline]
    fn area(&self, ph: f64, oq: f64, spread: f64) -> f64 {
        let lag = js_min(0.97 - oq, spread);
        let rear = self.local(ph, oq + lag);
        let front = if ph < lag { 0.0 } else { self.local(ph - lag, oq - lag) };
        0.5 * (rear + front)
    }

    /// Kinematic glottis. The inferior margin opens first and limits the closing
    /// flow, the superior margin limits the opening flow. For two cosine excursions
    /// separated by 2δ, the narrower gap is cos(|θ| + δ). Round their crossing at
    /// the crest and integrate a parabolic gap along the folds (area ∝ gap^1.5).
    /// The assumed modal phase lag is 54° across the active depth, reduced in head
    /// voice. Scale informed by Titze, Jiang & Hsiao (1993), 30–60°/mm in excised
    /// larynges. The driven oscillation keeps the score's period, including at rest.
    #[inline]
    fn local(&self, ph: f64, oq: f64) -> f64 {
        if ph >= oq {
            return 0.0;
        }
        let t = ph / oq;
        let u = 2.0 * (t - self.skew * t * (1.0 - t)) - 1.0;
        // Separate time open (t above) from the angular excursion up to
        // contact. With long open phases the old edge approached cos(π),
        // almost stopping both margins just before they met. The resulting
        // closure lost the upper partials even when the singer pressed harder.
        let extent = js_min(oq, self.extent);
        let edge = cos(PI * extent + self.delta);
        let angle = PI * extent * sqrt((u * u + 0.01) / 1.01);
        let gap = js_max(0.0, (cos(angle + self.delta) - edge) / (cos(self.delta) - edge));
        let width = sqrt(gap);
        gap * (width + self.sharp * (1.0 - width)) * (1.0 + 0.18 * self.load)
    }
}

/// Normalised area pulse (0..1) at cycle phase ph.
#[inline]
fn shape(ph: f64, oq: f64, skew: f64, sharp: f64) -> f64 {
    if ph >= oq {
        return 0.0;
    }
    let t = ph / oq;
    let s = clamp(skew, 0.3, 0.9);
    if t < s {
        return 0.5 - 0.5 * cos((PI * t) / s);
    }
    let u = (t - s) / (1.0 - s);
    let soft = 0.5 + 0.5 * cos(PI * u);
    let hard = cos(0.5 * PI * u);
    soft + (hard - soft) * sharp
}

#[test]
fn a_long_open_phase_still_closes_with_contact() {
    // Fraction of the aperture left 2% before contact. Extending the
    // open phase used to bring the edges nearly to rest at the midline.
    let remaining = |oq, sharp| CoverPulse::new(0.62, 0.4, sharp, 0.0, 1.0).local(0.98 * oq, oq);
    let modal = remaining(0.65, 0.7);
    let long = remaining(0.90, 0.7);
    assert!(long > 0.8 * modal && long > 2.0 * remaining(0.90, 0.1));
    assert_eq!(CoverPulse::new(0.62, 0.4, 0.7, 0.0, 1.0).local(0.90, 0.90), 0.0);
}

#[test]
fn staggered_contact_preserves_a_closed_phase() {
    let pulse = CoverPulse::new(0.62, 0.4, 0.7, 0.0, 1.0);
    let slit = |ph, oq, lag| pulse.area(ph, oq, lag);
    let local = |ph, oq| pulse.local(ph, oq);
    for ph in [0.01, 0.34, 0.59, 0.70] {
        assert_eq!(slit(ph, 0.6, 0.0), local(ph, 0.6));
    }
    // Only the posterior half is open before and after the shorter pulse.
    for ph in [0.02, 0.62] {
        assert_eq!(slit(ph, 0.6, 0.05), 0.5 * local(ph, 0.6 + 0.05));
    }
    assert!(slit(0.96, 0.94, 0.055) > 0.0);
    assert_eq!(slit(0.97, 0.94, 0.055), 0.0);
}

#[test]
fn mixed_voice_retains_contact_between_the_same_register_endpoints() {
    let folds = ParametricGlottis::new(96000.0);
    let opening = |register| {
        let p = GlottisParams { register, effort: 0.5, ..DEFAULT_GLOTTIS };
        register_shape(register, p.open_quotient, p.skew, p.closure_sharpness).0 - folds.compression(&p)
    };
    assert_eq!(opening(0.0), DEFAULT_GLOTTIS.open_quotient);
    assert_eq!(opening(1.0), opening(0.0) + REGISTER_OQ);
    assert!(opening(0.5) > opening(0.0) && opening(0.5) < (opening(0.0) + opening(1.0)) / 2.0);
    for k in 1..=20 {
        assert!(opening(k as f64 / 20.0) > opening((k - 1) as f64 / 20.0));
    }
}

#[test]
fn the_closing_edge_follows_contact_over_many_cycles() {
    let mut g = ParametricGlottis::new(96000.0);
    g.params.natural = 1.0;
    g.params.f0 = 330.0;
    g.params.effort = 0.5;
    // Same motor drive, different initial contact. After 50 ms about a
    // third of the difference should remain. The old slower response
    // retained nearly half and flattened changes within the vowel.
    let mut pressed = g.clone();
    pressed.contact = 1.0;
    for _ in 0..4800 {
        pressed.next(8.0 * CM_H2O);
        g.next(8.0 * CM_H2O);
    }
    assert!((0.28..0.40).contains(&(pressed.contact - g.contact)));

    let mut edges = Vec::new();
    for i in 0..3 * 96000 {
        g.next(8.0 * CM_H2O);
        assert!((0.0..=CONTACT_LAG).contains(&g.spread));
        if i > 48000 && i % 960 == 0 {
            edges.push((g.contact, g.spread));
        }
    }
    // The same local contact can have a different lengthwise delay on
    // attack and release. A fixed or instantaneous lag loses this motion.
    assert!(edges.iter().any(|(a, x)| edges.iter().any(|(b, y)| (a - b).abs() < 0.02 && (x - y).abs() > 0.012)));
}

#[test]
fn steady_phonation_moves_contact_slowly_without_retriggering_pitch() {
    // A straight three-second tone. Compare contact at 10 and 200 ms:
    // independent jitter should not pass for a changing vowel.
    for fs in [64000, 96000] {
        let mut folds = ParametricGlottis::new(fs as f64);
        folds.params.natural = 1.0;
        folds.params.f0 = 220.0;
        folds.params.vibrato_depth = 0.0;
        let mut trace = Vec::new();
        for i in 0..3 * fs {
            let area = folds.next(8.0 * CM_H2O);
            assert!(area.is_finite() && area >= 0.0);
            if i >= fs / 2 && i % (fs / 100) == 0 {
                assert!(folds.contact.abs() <= 2.0 && folds.voicing > 0.95);
                assert!((200.0..240.0).contains(&folds.f0_now));
                trace.push(folds.contact);
            }
        }
        let motion = |n: usize| {
            trace.iter().zip(&trace[n..]).map(|(a, b)| (b - a).abs()).sum::<f64>() / (trace.len() - n) as f64
        };
        let (fast, slow) = (motion(1), motion(20));
        assert!(slow > 0.1 && slow > 5.0 * fast, "{fs} Hz, 10 ms {fast}, 200 ms {slow}");
    }
}

#[cfg(test)]
mod reflex_tests {
    use super::*;

    #[test]
    fn an_impulse_returns_after_the_same_delay_at_each_rate_then_dies_away() {
        for fs in [16000.0, 44100.0, 48000.0, 88200.0, 96000.0, 192000.0] {
            let mut g = ParametricGlottis::new(fs);
            let mut first = None;
            let mut tail = 0.0_f64;
            for n in 0..(6.0 * fs / 32.0) as u32 {
                let t = n as f64 * 32.0 / fs;
                let drive = if t < 0.01 { 1.0 } else { 0.0 };
                let response = g.reflex.respond(drive, g.reflex_relax, g.reflex_step);
                if response < -0.001 && first.is_none() {
                    first = Some(t);
                }
                if t > 5.5 {
                    tail = tail.max(response.abs());
                }
            }
            let t = first.expect("missing inhibitory response");
            assert!((0.071..0.078).contains(&t), "{fs} Hz, first response {t}");
            assert!(tail < 0.0001, "{fs} Hz, tail {tail}");
        }
    }
}
