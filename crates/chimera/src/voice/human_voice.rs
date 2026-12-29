//! Real-time human voice: lungs → vocal folds → articulated airway, rendered at an
//! oversampled internal rate and decimated. The same code renders in real time (the browser's
//! AudioWorklet, a DAW's audio thread) and offline, sample for sample.

use super::human_airway::{ASPIRATION_HZ, GLOTTAL_ENTRANCE, HumanAirway};
use super::microphone::Microphone;
use super::stage::Stage;
use super::respiration::{ABDOMEN, ChestWall};
pub use super::singing_posture::VowelProfile;
use super::singing_posture::{FoldPreparation, PhraseRelease, PreparedBreath, SingingPosture, VowelDynamics, shape_swell};
use crate::airway::decimator::Decimator;
use crate::airway::network::HF_CORNER_HZ;
use crate::anatomy::geom::Vec2;
use crate::anatomy::human::{ArticKey, ArticPatch, BODY_FEMALE, BODY_MALE, HumanBody, N_ARTIC, tongue_body_in_head, tongue_body_in_jaw, tongue_carry_angle};
use crate::control::articulators::ArticulatorBank;
use crate::control::score::{Blended, ControlKey, Gesture, GestureScore, Label, N_CONTROL};
use crate::math::{Drift, PI, clamp, cos, exp, js_max, js_min, js_sign, js_trunc_i32, pow, sin, smoothstep, sqrt, tanh};
use crate::physics::CM_H2O;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceSource {
    /// target fundamental frequency (Hz)
    pub f0: f64,
    /// pitch glide time constant (s)
    pub glide: f64,
    /// lung pressure while breathing out (cmH2O); negative = ingressive
    pub pressure: f64,
    /// 0..1 breathy (abducted, chink)
    pub breathiness: f64,
    /// 0 lax … 1 pressed
    pub tension: f64,
    /// vocal fry 0..1
    pub fry: f64,
    /// jitter / shimmer / period doubling 0..1
    pub roughness: f64,
    pub vibrato_depth: f64,
    pub vibrato_rate: f64,
    /// random pitch drift (cents)
    pub drift: f64,
    /// false → whisper (no fold vibration)
    pub voiced: bool,
    /// 0 dark … 1 bright: how abruptly the folds close, at any tension. The default (0.25) leaves
    /// it to tension; it sits low because a spoken or sung voice already closes nearly as softly as
    /// the model can, so there is little room to darken and a lot to brighten.
    #[serde(default = "default_brightness")]
    pub brightness: f64,
    /// 0..1: how much air the lungs hold. 0 (the default) is a bottomless breath, as before; 1 a
    /// real vital capacity (about 4.8 L for the adult male, `LUNG_VC`), which a phrase spends and
    /// a pause in the breath refills; in between the capacity is VC/lungs, so the knob is
    /// continuous. See [`HumanVoice::lung_volume`].
    #[serde(default)]
    pub lungs: f64,
    /// 0..1: how well the breathing muscles hold the pressure against the lungs' recoil (hosts pass
    /// the Sing "support"). At 0 a full breath pushes harder and an emptying one sags; at 1 the
    /// pressure is the one asked for until the air runs short. Only with `lungs` > 0.
    #[serde(default)]
    pub lung_support: f64,
    /// 0..1: the body's part in the vibrato (0, the default, is the plain sine on f0). The lung
    /// pressure ([`VIB_LUNG`]) and the folds' tension swing in phase with the pitch, and the wave's
    /// extent and rate wander (`GlottisParams::vibrato_pulse`). Scaled by the vibrato's depth: no
    /// vibrato, no change.
    #[serde(default)]
    pub vibrato_pulse: f64,
    /// 0..1: a softer, darker voice (0, the default, is the voice as before). At 1 it does four
    /// things, each in proportion: the tract's upper formants are damped as measured
    /// (`AirwayNetwork::set_hf_loss`, multiple 12 at a 3 kHz corner: the model's boundary-layer
    /// losses lacked their growth with frequency); the folds stay open longer (open quotient
    /// +0.126); the posterior gap between the arytenoids is three times as wide; and the
    /// aspiration noise is a quarter as loud. A wider posterior gap leaks air through the closed
    /// phase, which damps the tract and steepens the spectral tilt (Södersten & Lindestad 1990;
    /// Hanson 1997, JASA 101:466). The quarter aspiration gain is a level set by ear: with the gap
    /// widened the breath noise was too loud. Human voice only.
    #[serde(default)]
    pub softness: f64,
    /// 0..1: pressure-responsive fold cover, voiced jet turbulence, upper formant losses
    /// and slow changes of adduction, pitch, breath and tract. Zero keeps the original voice.
    #[serde(default)]
    pub natural: f64,
    /// 0..1: slack cheeks. They swing with the voice, damp the first formant and are heard a little
    /// through the skin (`HumanAirway::set_cheeks`). `natural` relaxes them already.
    #[serde(default)]
    pub cheeks: f64,
    /// 0..1: the least head register the voice sings in, whatever the note (the score's register
    /// can only add to it). At 1 a falsetto: thin folds that never quite close.
    #[serde(default)]
    pub falsetto: f64,
    /// 0..1: false-fold constriction for a growl, enka's unari or a blues rasp.
    /// With Tissue the upper pair responds to flow through the glottis.
    #[serde(default)]
    pub growl: f64,
    /// 0..1: how much the voice shows a note outside its comfortable range (`BodyMix::range`): above it presses, the
    /// larynx climbs and the breath pushes; below it weakens and slackens. 0 (the default) sings every note alike.
    #[serde(default)]
    pub strain: f64,
    /// 0..1: the unsteadiness of a living voice (0, the default, has only `natural`'s): phrases that start and end a
    /// little hoarse, no two alike, patches of hoarseness that come and go, more of it short of air and outside the range,
    /// and with much `strain` a crack now and then. See [`HumanVoice::living`].
    #[serde(default)]
    pub raw: f64,
    /// 0..1: how hard the breath between phrases is drawn, and heard (0, the default: silent). Only with `lungs` > 0.
    #[serde(default)]
    pub inhale: f64,
    /// -1..1: air before contact through to a firm attack. Only the start of an outbreath changes.
    #[serde(default)]
    pub onset: f64,
    /// 0..1: keep more chest register under strong pressure, easing into head voice as it falls.
    #[serde(default)]
    pub chest: f64,
    /// 0: prescribed glottal pulse. 1: flow-driven self-oscillating fold pair.
    #[serde(default)]
    pub tissue: f64,
    /// Mass of the superior edge, 0.8..1.2 of the reference. Only with `tissue`.
    #[serde(default = "unit_material")]
    pub upper_mass: f64,
    /// Stiffness of the spring between the edges, 0.8..1.2 of the reference. Only with `tissue`.
    #[serde(default = "unit_material")]
    pub fold_coupling: f64,
    /// Viscous loss of the moving tissue, 0.8..1.2 of the reference. Only with `tissue`.
    #[serde(default = "unit_material")]
    pub fold_damping: f64,
    /// Resting membranous half-gap, 0.7..1.3 of the reference. Only with `tissue`.
    #[serde(default = "unit_material")]
    pub rest_gap: f64,
    /// Left and right tension factors 1±a for 0..0.12. Zero mirrors the folds.
    #[serde(default)]
    pub fold_asymmetry: f64,
    /// Abdominal share of static chest wall compliance, 0.14..0.55.
    #[serde(default = "default_abdomen")]
    pub abdomen: f64,
    /// Baseline larynx height shift (reference cm, −0.8..0.8).
    #[serde(default)]
    pub larynx_height: f64,
    /// Lateral width of the lower pharynx relative to neutral (0.75..1.30).
    #[serde(default = "unit_material")]
    pub pharynx_width: f64,
}

fn default_abdomen() -> f64 {
    ABDOMEN
}

fn unit_material() -> f64 {
    1.0
}

fn default_brightness() -> f64 {
    DEFAULT_SOURCE.brightness
}

/// `pressure` 7.2 holds what the folds read in vowels, 7.1-7.2 cmH₂O, once the lungs' port stopped taking
/// its 0.8 (hill-climb log, experiment 30).
pub const DEFAULT_SOURCE: VoiceSource = VoiceSource { f0: 110.0, glide: 0.06, pressure: 7.2, breathiness: 0.15, tension: 0.5, fry: 0.0, roughness: 0.1, vibrato_depth: 0.0, vibrato_rate: 6.0, drift: 5.0, voiced: true, brightness: 0.25, lungs: 0.0, lung_support: 0.0, vibrato_pulse: 0.0, softness: 0.0, natural: 0.0, cheeks: 0.0, falsetto: 0.0, growl: 0.0, strain: 0.0, raw: 0.0, inhale: 0.0, onset: 0.0, chest: 0.0, tissue: 0.0, upper_mass: 1.0, fold_coupling: 1.0, fold_damping: 1.0, rest_gap: 1.0, fold_asymmetry: 0.0, abdomen: ABDOMEN, larynx_height: 0.0, pharynx_width: 1.0 };

/// Base time constant for scored glides (s), before a natural singer anticipates a change.
pub const SCORE_GLIDE: f64 = 0.03;

/// Vocal effort from the lung pressure (cmH₂O). The folds read 0.8 less than the lungs while the
/// lungs' port took its share, so `(lungs − 3)/10` was this law on the same folds' pressure. The port's fix
/// moves neither the folds' pressure nor their effort (hill-climb log, experiment 32).
fn effort_at(pressure: f64) -> f64 {
    clamp((pressure.abs() - 2.2) / 10.0, 0.0, 1.0)
}

/// `Partial<VoiceSource>`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SourcePatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub f0: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub glide: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pressure: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub breathiness: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tension: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fry: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub roughness: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vibrato_depth: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vibrato_rate: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drift: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub voiced: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub brightness: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lungs: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lung_support: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vibrato_pulse: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub softness: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub natural: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cheeks: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub falsetto: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub growl: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strain: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub raw: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inhale: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub onset: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chest: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tissue: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upper_mass: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fold_coupling: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fold_damping: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rest_gap: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fold_asymmetry: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub abdomen: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub larynx_height: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pharynx_width: Option<f64>,
}

impl SourcePatch {
    /// Changes nothing (the `Default`, as a constant).
    pub const NONE: SourcePatch = SourcePatch { f0: None, glide: None, pressure: None, breathiness: None, tension: None, fry: None, roughness: None, vibrato_depth: None, vibrato_rate: None, drift: None, voiced: None, brightness: None, lungs: None, lung_support: None, vibrato_pulse: None, softness: None, natural: None, cheeks: None, falsetto: None, growl: None, strain: None, raw: None, inhale: None, onset: None, chest: None, tissue: None, upper_mass: None, fold_coupling: None, fold_damping: None, rest_gap: None, fold_asymmetry: None, abdomen: None, larynx_height: None, pharynx_width: None };

    pub fn f0(f0: f64) -> Self {
        SourcePatch { f0: Some(f0), ..Default::default() }
    }
    /// `Object.assign(source, patch)`
    pub fn apply(&self, s: &mut VoiceSource) {
        macro_rules! set {
            ($($f:ident),*) => { $( if let Some(x) = self.$f { s.$f = x; } )* };
        }
        set!(f0, glide, pressure, breathiness, tension, fry, roughness, vibrato_depth, vibrato_rate, drift, voiced, brightness, lungs, lung_support, vibrato_pulse, softness, natural, cheeks, falsetto, growl, strain, raw, inhale, onset, chest, tissue, upper_mass, fold_coupling, fold_damping, rest_gap, fold_asymmetry, abdomen, larynx_height, pharynx_width);
    }
    pub fn merge(&mut self, o: &SourcePatch) {
        macro_rules! set {
            ($($f:ident),*) => { $( if o.$f.is_some() { self.$f = o.$f; } )* };
        }
        set!(f0, glide, pressure, breathiness, tension, fry, roughness, vibrato_depth, vibrato_rate, drift, voiced, brightness, lungs, lung_support, vibrato_pulse, softness, natural, cheeks, falsetto, growl, strain, raw, inhale, onset, chest, tissue, upper_mass, fold_coupling, fold_damping, rest_gap, fold_asymmetry, abdomen, larynx_height, pharynx_width);
    }
    pub fn from_source(s: &VoiceSource) -> Self {
        SourcePatch {
            f0: Some(s.f0),
            glide: Some(s.glide),
            pressure: Some(s.pressure),
            breathiness: Some(s.breathiness),
            tension: Some(s.tension),
            fry: Some(s.fry),
            roughness: Some(s.roughness),
            vibrato_depth: Some(s.vibrato_depth),
            vibrato_rate: Some(s.vibrato_rate),
            drift: Some(s.drift),
            voiced: Some(s.voiced),
            brightness: Some(s.brightness),
            lungs: Some(s.lungs),
            lung_support: Some(s.lung_support),
            vibrato_pulse: Some(s.vibrato_pulse),
            softness: Some(s.softness),
            natural: Some(s.natural),
            cheeks: Some(s.cheeks),
            falsetto: Some(s.falsetto),
            growl: Some(s.growl),
            strain: Some(s.strain),
            raw: Some(s.raw),
            inhale: Some(s.inhale),
            onset: Some(s.onset),
            chest: Some(s.chest),
            tissue: Some(s.tissue),
            upper_mass: Some(s.upper_mass),
            fold_coupling: Some(s.fold_coupling),
            fold_damping: Some(s.fold_damping),
            rest_gap: Some(s.rest_gap),
            fold_asymmetry: Some(s.fold_asymmetry),
            abdomen: Some(s.abdomen),
            larynx_height: Some(s.larynx_height),
            pharynx_width: Some(s.pharynx_width),
        }
    }
}

pub const SCOPE_POINTS: usize = 256;
const SCOPE_LEN: usize = 4096;

/// Scalars at the head of the flat telemetry block, in order: phLen, orLen, velumPort, f0, voicing,
/// pLung, outRms, noiseLevel, noiseNode, gate, clock, then the array lengths nArtic, nPh, nOr,
/// nScope, nActive, then lungVolume (last, so the lengths kept their places when it came). The
/// arrays follow: artic, phAreas, orAreas, pressureRms (nPh+nOr), flow (nPh+nOr), glottalArea
/// (nScope), glottalFlow (nScope).
pub const TELE_HEADER: usize = 17;
/// Size of the active-label area: up to 4 × (length byte, 24 bytes).
pub const TELE_LABELS: usize = 4 * 25;

/// Fixed-size telemetry snapshot (~60 Hz) for visuals. Buffers are reused between snapshots.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceTelemetry {
    pub artic: Vec<f32>,
    pub ph_areas: Vec<f32>,
    pub or_areas: Vec<f32>,
    pub ph_len: f64,
    pub or_len: f64,
    pub pressure_rms: Vec<f32>,
    pub flow: Vec<f32>,
    pub velum_port: f64,
    pub glottal_area: Vec<f32>,
    pub glottal_flow: Vec<f32>,
    pub f0: f64,
    pub voicing: f64,
    pub p_lung: f64,
    pub out_rms: f64,
    pub noise_level: f64,
    pub noise_node: i32,
    pub gate: f64,
    /// voice clock (s) for score playheads
    pub clock: f64,
    /// the air in the lungs, 0 (residual volume) … 1 (vital capacity); 1 while `lungs` is off
    pub lung_volume: f64,
    /// labels of gestures active now (at most 4)
    pub active: Vec<Label>,
}

impl VoiceTelemetry {
    /// The snapshot as one flat block (see [`TELE_HEADER`]) and its active labels. Allocates only
    /// if `block` lacks the capacity.
    pub fn write_flat(&self, block: &mut Vec<f64>, labels: &mut [u8]) {
        let t = self;
        block.clear();
        block.extend_from_slice(&[t.ph_len, t.or_len, t.velum_port, t.f0, t.voicing, t.p_lung, t.out_rms, t.noise_level, t.noise_node as f64, t.gate, t.clock]);
        block.extend_from_slice(&[t.artic.len() as f64, t.ph_areas.len() as f64, t.or_areas.len() as f64, t.glottal_area.len() as f64, t.active.len() as f64, t.lung_volume]);
        debug_assert_eq!(block.len(), TELE_HEADER);
        for arr in [&t.artic, &t.ph_areas, &t.or_areas, &t.pressure_rms, &t.flow, &t.glottal_area, &t.glottal_flow] {
            block.extend(arr.iter().map(|x| *x as f64));
        }
        for (i, l) in t.active.iter().enumerate() {
            let bytes = l.as_bytes();
            labels[i * 25] = bytes.len() as u8;
            labels[i * 25 + 1..i * 25 + 1 + bytes.len()].copy_from_slice(bytes);
        }
    }

    /// Room for every array at `n_tract` tube sections, so later snapshots of up to that size don't
    /// allocate. `block` is the flat block for [`VoiceTelemetry::write_flat`].
    pub fn reserve(&mut self, n_tract: usize, block: &mut Vec<f64>) {
        fn room<T>(v: &mut Vec<T>, n: usize) {
            v.reserve(n.saturating_sub(v.len()));
        }
        room(&mut self.artic, N_ARTIC);
        room(&mut self.ph_areas, n_tract);
        room(&mut self.or_areas, n_tract);
        room(&mut self.pressure_rms, n_tract);
        room(&mut self.flow, n_tract);
        room(&mut self.glottal_area, SCOPE_POINTS);
        room(&mut self.glottal_flow, SCOPE_POINTS);
        room(&mut self.active, 4);
        room(block, TELE_HEADER + N_ARTIC + 4 * n_tract + 2 * SCOPE_POINTS);
    }
}

#[derive(Clone, Debug)]
pub struct HumanVoice {
    pub fs_out: f64,
    pub m: usize,
    pub fs: f64,
    pub airway: HumanAirway,
    pub glottis: crate::sources::glottis::ParametricGlottis,
    pub artic: ArticulatorBank,
    pub source: VoiceSource,
    dec: Decimator,
    stage: Stage,
    pub(crate) vowel_dynamics: VowelDynamics,
    receiver: Microphone,
    receiver_live: bool,
    // Differentiate at the network tick, before the shared decimation delay.
    radiation: [Decimator; 2],
    last_flow: [f64; 2],
    right_dc: [f64; 2],
    /// internal samples per control step
    ctrl_every: usize,
    ctrl_counter: i64,
    /// breath gate 0..1 (note on/off)
    pub gate: f64,
    gate_target: f64,
    /// time left (s) during which a release of the gate follows the score's own breath ramp
    score_breath_hold: f64,
    /// Time from the start of an outbreath, capped once the onset has passed.
    phrase_age: f64,
    /// Counts from the last quiet breath. A tissue cycle can straddle a control tick.
    phrase_cycles: u32,
    /// Fraction of driven posterior closure withheld during a light attack.
    closure_relief: f64,
    /// Part of the upper margin left out of the moving mass in a light head voice.
    upper_unloading: f64,
    p_lung: f64,
    /// lung pressure applied this sample, ramped toward `p_lung` across the control block
    p_lung_now: f64,
    p_lung_step: f64,
    /// the lung port's flow below its corner (cm³/s)
    lung_flow: f64,
    /// the lungs' air (0 residual … 1 vital capacity) while `source.lungs` > 0
    lung_volume: f64,
    wall: ChestWall,
    /// the lung port's flow summed over this control block (cm³/s · samples)
    lung_acc: f64,
    /// how long the breath has been off (s), up to a second
    lung_off: f64,
    f0: f64,
    pub output_gain: f64,
    dc_x: f64,
    dc_y: f64,
    dc_coef: f64,
    // telemetry accumulators
    rms_acc: Vec<f64>,
    rms_count: u32,
    flow_sm: Vec<f64>,
    scope_area: Vec<f32>,
    scope_flow: Vec<f32>,
    scope_pos: usize,
    cycle_starts: [usize; 8],
    cycle_idx: usize,
    last_phase: f64,
    out_acc: f64,
    out_count: u32,
    sub: u32,
    /// gestural score and voice clock (s)
    pub score: GestureScore,
    pub clock: f64,
    blend: [Blended; N_CONTROL],
    base_abduction: f64,
    base_posterior: f64,
    base_closure: f64,
    /// the register the score sets (0 chest .. 1 head), smoothed over [`REGISTER_TAU`]
    register: f64,
    score_f0: Option<f64>,
    prepared_breath: Option<PreparedBreath>,
    release: PhraseRelease,
    fold_preparation: FoldPreparation,
    /// Last control tick's rate multiplier, including when the base rate itself is zero.
    vibrato_rate_scale: f64,
    lim_env: f64,
    lim_hold: i64,
    lim_hold_n: i64,
    lim_release: f64,
    /// tissue may compress this far (cm) before the palate stops the articulator
    pub max_penetration: f64,
    /// pitch bend (ratio), on top of whatever sets the pitch
    pub bend: f64,
    /// smoothed pitch bend ratio
    pub(crate) bend_sm: f64,
    /// pitch glide time constant while a score controls pitch (s), floored at [`SCORE_GLIDE`]
    pub score_glide: f64,
    /// optional pitch-bend glide time constant override (s); `None` uses [`SCORE_GLIDE`] while a
    /// score controls pitch and `source.glide` otherwise
    pub bend_glide: Option<f64>,
    /// slow 1/f physiological drift for breath pressure and subtle articulator life (`natural` > 0)
    breath_drift: Drift,
    breath_wander: f64,
    tract_drift: [Drift; 3],
    /// the posterior gap the source sets (cm²), before a hoarse moment's
    base_chink: f64,
    /// `HumanAirway::aspiration_scale` as the source sets it
    base_aspiration: f64,
    live: Living,
}

/// What the note, the air and chance are doing to the voice now ([`HumanVoice::living`]).
#[derive(Clone, Debug)]
struct Living {
    /// how far past the top (0..1) and the bottom of the range the note is, times `strain`
    up: f64,
    down: f64,
    /// 0..1, smoothed
    hoarse: f64,
    /// comes and goes over seconds
    patches: Drift,
    rng: crate::math::Rng,
    /// this phrase's own share of a rough start, and how long it has been voiced (s)
    start: f64,
    voiced: f64,
    /// what is left of a crack (s), and until the next may come
    crack: f64,
    rest: f64,
    /// how hard the breath is being drawn (1 usual), smoothed; and as this one was begun
    inhaling: f64,
    depth: f64,
    /// what is left of it (s); it has been drawn, this rest; and it is still to come (the lungs wait)
    left: f64,
    drawn: bool,
    waiting: bool,
}

impl Living {
    fn finish_voicing(&mut self) {
        if self.voiced > 0.0 {
            self.voiced = 0.0;
            self.start = self.rng.next();
        }
    }

    // A source patch between control ticks changes the base, keeping the current performance.
    fn extra_gap(&self, k2: f64) -> f64 {
        (HOARSE_GAP * self.hoarse + LAX_GAP * self.down) * k2
    }

    fn aspiration(&self, base: f64, k: f64, inhale: f64) -> f64 {
        let scale = base * (1.0 + HOARSE_NOISE * self.hoarse);
        if self.inhaling == 0.0 {
            return scale;
        }
        let inhale = clamp(inhale, 0.0, 1.0);
        scale * (1.0 + (INHALE_NOISE * k * k * k * k * inhale * sqrt(inhale) - 1.0) * js_min(1.0, self.inhaling))
    }
}

// ---- the lungs (`VoiceSource::lungs`)

/// The adult male's vital capacity (cm³): about 4.8 L for a young man of 1.75 m. Bodies scale it by
/// their size cubed (`HumanBody::scale` k: 0.9 → 3.5 L for the adult female, 0.74 → 1.9 L for the
/// child). A guess.
pub const LUNG_VC: f64 = 4800.0;
/// A full breath: a singer breathes in to about 85 % of the vital capacity, and the voice starts
/// there. A guess.
pub const LUNG_FULL: f64 = 0.85;
/// Below this share of the vital capacity (1.2 L for the adult male) the expiratory muscles can no
/// longer hold the pressure, which falls smoothly to nothing at the residual volume. A guess.
pub const LUNG_KNEE: f64 = 0.25;
/// The lungs' recoil the muscles fail to cancel at `lung_support` 0, relative to the pressure
/// asked for, per unit of vital capacity away from [`LUNG_RECOIL_REST`]: +18 % just after a full
/// breath, −12 % near empty. A guess.
pub const LUNG_RECOIL: f64 = 0.35;
/// ... and where the recoil is neither help nor hindrance (share of the vital capacity). A guess.
pub const LUNG_RECOIL_REST: f64 = 0.35;
/// The breath counts as off once the gate's goal is below this ...
const LUNG_OFF: f64 = 0.02;
/// ... and a breath is taken once it has been off this long (s). A guess.
pub const LUNG_REACTION: f64 = 0.04;
/// The fastest breath in (cm³/s for the adult male, scaled by k³) while the lungs are still fairly
/// full: a quick sung catch breath. With the reaction time a 0.3 s gap takes back about 0.65 L;
/// lower in the lungs it is faster ([`LUNG_INHALE_DEEP`]). A guess.
pub const LUNG_INHALE: f64 = 2500.0;
/// ... slowing as the lungs near a full breath, with this time constant (s). A guess.
pub const LUNG_INHALE_TAU: f64 = 0.25;
/// Short of air a singer pulls harder: the fastest breath in rises smoothly (a smoothstep in the
/// lungs' volume) from [`LUNG_INHALE`] at [`LUNG_DEEP_FROM`] and above to this many times it at
/// [`LUNG_DEEP_AT`] and below (5 L/s for the adult male, well inside a man's peak inspiratory flow
/// of 6-8 L/s). So a song breathing only in catch breaths settles instead of drifting down to the
/// knee. A guess.
pub const LUNG_INHALE_DEEP: f64 = 2.0;
/// ... from this share of the vital capacity ...
pub const LUNG_DEEP_FROM: f64 = 0.6;
/// ... to this one.
pub const LUNG_DEEP_AT: f64 = 0.4;

// ---- a living voice (`VoiceSource::strain`, `raw`, `inhale`). No measured amounts were found for most of this: design
// values, set against one singer where he shows them (hill-climb log, "Endless lungs, no strain")

/// How far past an end of the range (semitones) the voice is at its worst.
const STRAIN_REACH: f64 = 8.0;
/// At the worst, how far the larynx climbs (cm), and the breath pushed (up) or lost (down), as a share.
const STRAIN_LARYNX: f64 = 0.6;
const STRAIN_BREATH: f64 = 0.22;
/// The leak (cm²) of a wholly hoarse voice, and of one far under its range; and the breath hoarseness wastes.
const HOARSE_GAP: f64 = 0.05;
const LAX_GAP: f64 = 0.015;
const HOARSE_BREATH: f64 = 0.12;
/// How many times louder the breath through wholly hoarse folds is, besides what the leak gives.
const HOARSE_NOISE: f64 = 3.0;
/// A `raw` voice's hoarseness when nothing is the matter, in proportion and in the square (at 0.5 its harmonics stand
/// 21 dB over the noise at A3, as PJS's singer's do, and 24 without; at 1 it is a husky voice); how fast a phrase's
/// rough start clears (s); and the air (share of the vital capacity) under which it is short: singers end phrases at
/// 24-43 %.
const RAW_ALWAYS: (f64, f64) = (0.10, 0.30);
const RAW_START: f64 = 0.08;
const RAW_SHORT: (f64, f64) = (0.42, 0.18);
/// A crack comes above this much `strain` x `raw` past the top, at most so often a second.
const CRACK_FROM: f64 = 0.3;
const CRACK_RATE: f64 = 1.5;
/// The breath in: the suction (cmH₂O), the folds' gap (cm²), how fast it starts and stops (s), and how many times louder
/// than the folds' own its noise is at `inhale` 1 (the throat and the mouth, which the model has no jets in, make most of
/// it): 15 dB under the voice to the ear, more than PJS's singer's loudest (his median 25 under, 10-90 %: 38-18). At 0.25
/// it stands 27 or more under; it is less for a smaller body, whose voice is softer. The dial turns the noise alone: with less suction the jet falls under its threshold and stops.
const INHALE_PRESSURE: f64 = 5.0;
const INHALE_GAP: f64 = 0.45;
const INHALE_TAU: (f64, f64) = (0.07, 0.012);
const INHALE_NOISE: f64 = 11.0;
/// The upper edge (Hz) of that noise: an open throat's jets are wide, and his fall off over 3.5 kHz.
const INHALE_HZ: f64 = 1200.0;
/// How long it takes (s), and more for each vital capacity to refill (singers' last 170-490 ms); and how long before the
/// next entry it is over.
const INHALE_TIME: (f64, f64) = (0.22, 0.6);
const INHALE_BEFORE: f64 = 0.035;
/// A gap with less time than this (s) for a breath goes without, unless the lungs want this much (share of the vital
/// capacity).
const INHALE_LEAST: f64 = 0.12;
const INHALE_NEED: f64 = 0.25;

/// Time constant (s) of the register's glide between chest and head voice: a leap across the break
/// slides the pulse's shape over about 0.2 s rather than switching it.
pub const REGISTER_TAU: f64 = 0.065;

/// The lung pressure's swing with the vibrato at `vibrato_pulse` 1 and a 50-cent vibrato (a share of
/// the pressure, in phase with f0; see `GlottisParams::vibrato_pulse`). The laryngeal and breathing
/// muscles move together in a singer's vibrato; about ±5 %. A guess, tuned by measurement
/// (tests/sung_vibrato.rs).
pub const VIB_LUNG: f64 = 0.055;

/// At `softness` 1: the high-frequency loss's multiple of the viscous resistance (corner
/// [`HF_CORNER_HZ`]), fitted to measured closed-glottis bandwidths and chosen by ear (see
/// `AirwayNetwork::set_hf_loss`) ...
pub const SOFT_HF_LOSS: f64 = 12.0;
/// ... what it adds to the open quotient ...
pub const SOFT_OPEN_QUOTIENT: f64 = 0.126;
/// ... and the aspiration noise's gain, a level set by ear.
pub const SOFT_ASPIRATION: f64 = 0.25;

// ---- natural voice (`VoiceSource::natural`)
/// Moderate vocal-tract high-frequency boundary-layer loss at `natural` 1 (3 kHz corner): widens
/// unnaturally sharp 12-36 Hz upper formants without dulling the voice or altering aspiration.
pub const NAT_HF_LOSS: f64 = 6.0;
/// How much of the posterior gap (cm², a man's) the natural folds close: 0.0125 -> 0.0006 at the
/// default breathiness, and breathiness past it leaks as before. The tube above the folds rings only
/// while they are shut (Kitamura et al. 2006, JASA 120, 239: 3.0-3.7 kHz, gone with the glottis open),
/// so air leaking through the closed phase damped it: a muffled voice, worst on /u o/. A quiet voice
/// keeps the gap (`CLOSING_EFFORT`). Set by one real singer's spectrum (hill-climb log, "air through closed folds"), not a measured area.
pub const NAT_CLOSED_GAP: f64 = 0.0119;
/// The heat the air gives the walls, as a share of the viscous loss: (γ − 1)/√Pr with γ 1.4 and Pr 0.71
/// (the ratio of the two boundary layers' losses; Flanagan 1972, ch. 3). The network has only the viscous part.
const HEAT_LOSS: f64 = 0.476;
/// Voiced jet dipole gain as a fraction of lung pressure. The actual flow at the
/// glottal port sets the turbulent fraction, including during partial closures.
pub const NAT_VOICED_TURB: f64 = 0.0024;
/// ... and how much steadier a singer's voice is than a speaker's, as shares of the breath noise, the jitter and the
/// shimmer. 20 singers' straight tones have 8-13 dB less between the harmonics than ours had
/// (hill-climb log, "twenty singers").
const NAT_LESS_ASPIRATION: f64 = 0.4;
const NAT_LESS_JITTER: f64 = 0.4;
const NAT_LESS_SHIMMER: f64 = 0.5;
/// The gap (cm²) a full falsetto leaves between folds that only touch at their edges, on top of the
/// voice's own. A design value.
const FALSETTO_CHINK: f64 = 0.012;
/// Slow physiological breath-pressure wander (fraction of p_lung) at `natural` 1 (~±0.6 dB).
pub const NAT_BREATH_DRIFT: f64 = 0.065;
/// ... no faster than the breathing muscles move (s): the pressure moves the pitch too, and a raw 1/f wander was
/// heard as hoarseness, 5-6 dB of noise between a man's harmonics (hill-climb log, "twenty singers").
const NAT_BREATH_TAU: f64 = 0.15;

/// How many times the airway is oversampled at this output rate: the smallest factor that puts
/// the simulation above 60 kHz (2× at 44.1 and 48 kHz, 1× at 88.2 and 96 kHz). The tubes keep a
/// minimum section count, so a lower simulation rate makes the sections shorter than one step of
/// sound and the airway blows up: at 2× a 16 kHz output (a Bluetooth headset's) went NaN within a
/// second, and 24 kHz ran at the limiter ceiling (issue #33).
pub fn oversample_for(fs_out: f64) -> usize {
    js_max(1.0, (60000.0 / fs_out).floor() + 1.0) as usize
}

impl HumanVoice {
    /// A voice rendering at `fs_out`, simulating at `fs_out · oversample`.
    pub fn new(fs_out: f64, body: HumanBody, oversample: usize) -> Self {
        Self::with_score(fs_out, body, oversample, GestureScore::new())
    }

    pub(crate) fn with_score(fs_out: f64, body: HumanBody, oversample: usize, score: GestureScore) -> Self {
        let m = oversample;
        let fs = fs_out * m as f64;
        let airway = HumanAirway::new(fs, body);
        let seed = |id| crate::math::take_seed(id, body.take);
        let n_tract = airway.n_ph + airway.n_or;
        let mut v = HumanVoice {
            fs_out,
            m,
            fs,
            airway,
            glottis: crate::sources::glottis::ParametricGlottis::with_take(fs, body.take),
            artic: ArticulatorBank::new(),
            source: DEFAULT_SOURCE,
            dec: Decimator::new(m),
            stage: Stage::default(),
            vowel_dynamics: VowelDynamics::default(),
            receiver: Microphone::new(fs_out),
            receiver_live: false,
            radiation: [Decimator::new(m), Decimator::new(m)],
            last_flow: [0.; 2],
            right_dc: [0.; 2],
            ctrl_every: 64 * m,
            ctrl_counter: 0,
            gate: 0.0,
            gate_target: 0.0,
            score_breath_hold: 0.0,
            phrase_age: 0.0,
            phrase_cycles: 0,
            closure_relief: 0.0,
            upper_unloading: 0.0,
            p_lung: 0.0,
            p_lung_now: 0.0,
            p_lung_step: 0.0,
            lung_flow: 0.0,
            lung_volume: LUNG_FULL,
            wall: ChestWall::new(body.scale, 64. / fs_out),
            lung_acc: 0.0,
            lung_off: 0.0,
            f0: DEFAULT_SOURCE.f0,
            output_gain: 5.5e-7,
            dc_x: 0.0,
            dc_y: 0.0,
            dc_coef: exp((-2.0 * PI * 25.0) / fs_out),
            rms_acc: vec![0.0; n_tract],
            rms_count: 0,
            flow_sm: vec![0.0; n_tract],
            scope_area: vec![0.0; SCOPE_LEN],
            scope_flow: vec![0.0; SCOPE_LEN],
            scope_pos: 0,
            cycle_starts: [0; 8],
            cycle_idx: 0,
            last_phase: 0.0,
            out_acc: 0.0,
            out_count: 0,
            sub: 0,
            score,
            clock: 0.0,
            blend: [Blended::default(); N_CONTROL],
            base_abduction: 0.0,
            base_posterior: 0.0,
            base_closure: 0.0,
            register: 0.0,
            score_f0: None,
            prepared_breath: None,
            release: PhraseRelease::default(),
            fold_preparation: FoldPreparation::default(),
            vibrato_rate_scale: 1.0,
            lim_env: 0.0,
            lim_hold: 0,
            lim_hold_n: crate::math::js_round(0.025 * fs_out) as i64,
            lim_release: exp(-1.0 / (0.2 * fs_out)),
            max_penetration: 0.1,
            bend: 1.0,
            bend_sm: 1.0,
            score_glide: SCORE_GLIDE,
            bend_glide: None,
            breath_drift: Drift::new(fs / (64.0 * m as f64), 0.45, seed(6101)),
            breath_wander: 0.0,
            tract_drift: [
                Drift::new(fs / (64.0 * m as f64), 0.55, seed(6203)),
                Drift::new(fs / (64.0 * m as f64), 0.62, seed(6301)),
                Drift::new(fs / (64.0 * m as f64), 0.48, seed(6421)),
            ],
            base_chink: 0.0,
            base_aspiration: 1.0,
            live: Living { up: 0.0, down: 0.0, hoarse: 0.0, patches: Drift::new(fs / (64.0 * m as f64), 0.35, seed(6551)), rng: crate::math::Rng::new(seed(6673)), start: 0.5, voiced: 0.0, crack: 0.0, rest: 0.0, inhaling: 0.0, depth: 0.0, left: 0.0, drawn: false, waiting: false },
        };
        let x = v.artic.x;
        v.airway.apply(&x, 0.0);
        v.airway.net.snap_to_targets();
        // a level match: at their higher f0 smaller bodies radiate more for the same flow, since the
        // output is the flow's derivative (a ramp from the adult female's scale up to the adult
        // male's, so blended bodies have no step)
        let sc = v.airway.body.scale;
        v.output_gain *= if sc >= 1.0 {
            1.0
        } else if sc <= 0.9 {
            0.875
        } else {
            0.875 + 0.125 * (sc - 0.9) / 0.1
        };
        v.apply_source();
        v
    }

    /// The defaults the browser uses: male body, oversampled by [`oversample_for`].
    pub fn with_defaults(fs_out: f64) -> Self {
        Self::new(fs_out, BODY_MALE, oversample_for(fs_out))
    }

    pub fn set_articulation(&mut self, values: &ArticPatch, tip_free: Option<bool>) {
        if let Some(t) = tip_free {
            self.artic.tip_free = t;
        }
        self.artic.set_target(values);
    }

    /// Blend the standard open vowel response toward the measured pp/mf/ff
    /// contrasts. This performance setting leaves the voice and score alone.
    pub fn set_vowel_dynamics(&mut self, amount: f64, profile: VowelProfile) {
        let amount = if amount.is_finite() { amount.clamp(0., 1.) } else { 0. };
        self.vowel_dynamics = VowelDynamics { amount, profile };
    }

    pub fn stage(&self) -> Stage {
        self.stage
    }

    /// Replace the whole set of individual masses, preserving oscillation and pose.
    /// Use the rows of tools/anatomy/parts.tsv in ID order. Each edit is the link
    /// index, moving group index (-1 for a rigid part), multiplier (0.5 to 1.5),
    /// and the two sets of four reference measurements in SI units. Skip unchanged
    /// parts. An empty iterator restores the reference distribution.
    pub fn set_body_masses(&mut self, changes: impl Iterator<Item = [f64; 11]>) -> Result<(), &'static str> {
        self.wall.body.as_mut().ok_or("body unavailable")?.set_masses(changes)
    }

    pub(crate) fn copy_body_masses(&mut self, from: &Self) {
        if let (Some(body), Some(previous)) = (&mut self.wall.body, &from.wall.body) {
            body.copy_masses(previous);
        }
    }

    /// Preparation advances the voice clock, but the host may still change
    /// position several times before the singer takes a breath.
    pub(crate) fn install_stage(&mut self, stage: Stage) {
        self.receiver_live = false;
        self.set_stage(stage);
    }

    /// Retarget the performer and the free-field receiver without rebuilding the airway.
    pub fn set_stage(&mut self, stage: Stage) {
        let s = stage.clamped();
        self.stage = s;
        if let Some(body) = &mut self.wall.body {
            body.configure(s);
        }
        let active = self.receiver.active();
        self.receiver.configure(s.mic, [s.mic_x, s.mic_y, s.mic_z], s.mic_width, self.airway.body.scale, s.head_pitch());
        if s.mic && !active {
            for filter in &mut self.radiation {
                filter.clear_history();
            }
            self.last_flow = [self.airway.rad_lips, self.airway.rad_nose].map(|id| self.airway.net.radiated_flow(id));
            self.right_dc = [self.dc_x, self.dc_y];
        }
        if !self.receiver_live && (s.mic || active) {
            self.receiver.clear();
        }
    }

    pub fn set_source(&mut self, values: &SourcePatch) {
        // Controllers often resend the same value every block. Reapplying
        // the source during an attack would replace the effort actually
        // supplied by the breath with the full-pressure setting.
        let mut next = self.source;
        values.apply(&mut next);
        if next == self.source {
            return;
        }
        // Read directly on the next control tick. A change in posture
        // must not restart the folds or reset a pressure ramp.
        let posture = VoiceSource {
            abdomen: next.abdomen,
            larynx_height: next.larynx_height,
            pharynx_width: next.pharynx_width,
            ..self.source
        };
        if next == posture {
            self.source = next;
            return;
        }
        // A material-only edit must not reset pressure, adduction or
        // any performer controls, including in the other source mode.
        let material_only = next == VoiceSource {
            upper_mass: next.upper_mass, fold_coupling: next.fold_coupling,
            fold_damping: next.fold_damping, rest_gap: next.rest_gap,
            fold_asymmetry: next.fold_asymmetry, ..posture
        };
        self.source = next;
        if material_only {
            self.apply_folds();
        } else {
            self.apply_source();
        }
    }

    /// Add gestures (times on the voice clock).
    pub fn schedule(&mut self, gestures: &[Gesture]) {
        for &g in gestures {
            self.schedule_one(g);
        }
    }

    pub(crate) fn schedule_one(&mut self, g: Gesture) {
        if self.score.room() != 0 && self.prepared_breath.is_some_and(|b| b.affected(&g)) {
            self.prepared_breath = None;
        }
        self.release.invalidate();
        self.score.push_scheduled(g);
    }

    /// End the open-ended gestures with this tag now (a sung note's key was released).
    pub fn release(&mut self, tag: f64) {
        self.score.release(tag, self.clock);
    }

    /// Cancel scheduled gestures (speech stops; the voice returns to the performer's posture).
    pub fn cancel_score(&mut self) {
        self.score.clear();
        self.release.invalidate();
        self.prepared_breath = None;
        self.fold_preparation = FoldPreparation::default();
        self.set_fold_load(0.0, 0.0);
    }

    /// breath/voice on (1) or off (0); intermediate values scale the pressure
    pub fn set_gate(&mut self, level: f64) {
        self.gate_target = clamp(level, 0.0, 1.5);
        if self.gate_target >= 1.0 {
            self.set_fold_load(0.0, 0.0);
        }
    }

    fn set_fold_load(&mut self, relief: f64, unloading: f64) {
        if relief != self.closure_relief {
            self.closure_relief = relief;
            let scale = self.airway.body.scale;
            let g = &mut self.glottis.params;
            g.closed_gap = NAT_CLOSED_GAP * g.contact_strength * (scale * scale) * (1.0 - relief);
        }
        if unloading != self.upper_unloading {
            self.upper_unloading = unloading;
            self.apply_folds();
        }
    }

    fn apply_folds(&mut self) {
        let s = self.source;
        let body = self.airway.body;
        let material = crate::sources::tissue::Material {
            upper_mass: js_max(0.8, clamp(s.upper_mass, 0.8, 1.2) * (1.0 - self.upper_unloading)),
            coupling: clamp(s.fold_coupling, 0.8, 1.2),
            damping: clamp(s.fold_damping, 0.8, 1.2),
            gap: clamp(s.rest_gap, 0.7, 1.3),
            asymmetry: clamp(s.fold_asymmetry, 0.0, 0.12),
        };
        self.glottis.set_tissue(s.tissue >= 0.5, body.fold_length, body.scale, material);
    }

    fn apply_source(&mut self) {
        if !SingingPosture::can_lighten(&self.source) {
            self.closure_relief = 0.0;
            self.upper_unloading = 0.0;
        }
        self.apply_folds();
        let s = self.source;
        let body = self.airway.body;
        // The flow solver sees the same slit length as the moving margins.
        // The prescribed source historically uses the overall body scale.
        let length = if s.tissue >= 0.5 { body.fold_length } else { body.scale };
        self.airway.net.set_glottal_slit(self.airway.glottis_port, crate::sources::tissue::LENGTH * length, s.tissue >= 0.5);
        let g = &mut self.glottis.params;
        let k2 = self.airway.body.scale * self.airway.body.scale;
        // the pulse's peak area is the vibrating fold's length by how far its edge swings
        g.amplitude = 0.17 * body.fold_length * body.scale * (if s.voiced { 1.0 } else { 0.0 });
        // A source change in the middle of a scored note keeps what the score has put on the
        // abduction, the vibrato and the effort (the control step sets them again): dropping them
        // until that step made a stream of changes (aftertouch) crackle.
        let scored = g.abduction - self.base_abduction;
        self.base_abduction = (if s.voiced { 0.1 * s.breathiness * s.breathiness } else { 0.2 + 0.1 * s.breathiness }) * k2;
        g.abduction = self.base_abduction + scored;
        // A breathy singer can keep a posterior gap without pulling the
        // entire vibrating edge apart. Consonant abduction stays separate.
        let onset = g.posterior - self.base_posterior;
        self.base_posterior = if s.voiced { self.base_abduction * 0.60 * smoothstep(0.28, 0.55, s.breathiness) } else { 0.0 };
        g.posterior = self.base_posterior + onset;
        self.base_closure = 0.0;
        // Most voices, women's and trained singers' included, leave a small posterior gap between
        // the arytenoids through the closed phase (Södersten & Lindestad 1990). It leaks a little
        // air and damps the tract, which lifts H1 and the band below 500 Hz.
        // `softness` widens the gap (×3 at 1), opens the folds longer and damps the tract's upper
        // formants (see `VoiceSource::softness`); at 0 every term below is as it was.
        let soft = clamp(s.softness, 0.0, 1.0);
        let nat = clamp(s.natural, 0.0, 1.0);
        let gap = 0.008 + 0.03 * s.breathiness;
        // a singer's folds leave next to none of it, unless the voice is soft
        g.closed_gap = NAT_CLOSED_GAP * (1.0 - soft) * k2 * (1.0 - self.closure_relief);
        g.contact_strength = 1.0 - soft;
        g.inverse_area_scale = 1.0 / k2;
        // Length sets the vibrating area and pitch range. How firmly the
        // edges meet follows their depth, even on a short, thick pair.
        g.thick = clamp(1.0 - body.open_phase / BODY_FEMALE.open_phase, 0.0, 1.0);
        g.thickness = body.thickness;
        if soft > 0.0 {
            g.chink = gap * (1.0 + 2.0 * soft) * k2;
            g.open_quotient = 0.78 - 0.36 * s.tension + body.open_phase + SOFT_OPEN_QUOTIENT * soft;
            // the breath noise at a quarter at 1: a level set by ear
            self.airway.aspiration_scale = pow(SOFT_ASPIRATION, soft);
        } else {
            g.chink = gap * k2;
            g.open_quotient = 0.78 - 0.36 * s.tension + body.open_phase;
            self.airway.aspiration_scale = 1.0;
        }
        g.natural = nat;
        self.airway.aspiration_scale *= 1.0 - NAT_LESS_ASPIRATION * nat;
        self.base_aspiration = self.airway.aspiration_scale;
        self.airway.aspiration_scale = self.live.aspiration(self.base_aspiration, body.scale, s.inhale);
        self.airway.natural = nat;
        g.growl = clamp(s.growl, 0.0, 1.0);
        // a singer at ease has loose cheeks: firm walls left the first formant ringing too long
        self.airway.set_cheeks(nat + clamp(s.cheeks, 0.0, 1.0));
        let falsetto = clamp(s.falsetto, 0.0, 1.0);
        if falsetto > 0.0 {
            g.chink += FALSETTO_CHINK * falsetto * k2;
        }
        self.base_chink = g.chink;
        g.chink += self.live.extra_gap(k2);
        self.airway.net.set_hf_loss(js_max(SOFT_HF_LOSS * soft, NAT_HF_LOSS * nat), HF_CORNER_HZ);
        self.airway.net.viscous_scale = 1.0 + HEAT_LOSS * nat;
        // Zhang 2016 (JASA 139, 1493, table II): closed quotient −0.0247 per degree of resting angle, in a 3D
        // model whose 0-4° open 0-10.1 mm². It's secondary there to the folds' thickness (hill-climb log, experiment 32)
        g.open_with_abduction = 0.98;
        // The folds close along their length and depth over a return phase, not all at once, so
        // a sung or spoken voice closes softly (0.22 at tension 0.55): an abrupt closure put
        // 3-8 dB too much energy above 2 kHz. Pressing harder than that brings the abrupt closure
        // back, up to 0.95 at full tension, so a pressed voice still has its edge. Brightness moves
        // the closure from there, and shortens or lengthens the closing phase: 0 closes as softly as
        // the model allows, 1 about as abruptly as a pressed voice.
        let bright = s.brightness - DEFAULT_SOURCE.brightness;
        let by_tension = 0.4 * s.tension + 1.375 * js_max(0.0, s.tension - 0.6);
        g.closure_sharpness = clamp(by_tension + 0.8 * bright, 0.0, 1.0);
        g.skew = 0.56 + 0.16 * s.tension + 0.2 * bright;
        g.fry = s.fry;
        // Jitter of a healthy, trained voice at the default roughness (0.1): about 0.45 %, well
        // under the clinical threshold (MDVP: 1.04 %).
        g.jitter = (0.0021 + 0.0245 * s.roughness) * (1.0 - NAT_LESS_JITTER * nat);
        g.shimmer = (0.02 + 0.22 * s.roughness) * (1.0 - NAT_LESS_SHIMMER * nat);
        g.diplophonia = if s.roughness > 0.5 { (s.roughness - 0.5) * 1.4 } else { 0.0 };
        g.vibrato_rate = s.vibrato_rate * self.vibrato_rate_scale;
        g.vibrato_pulse = clamp(s.vibrato_pulse, 0.0, 1.0);
        g.drift = s.drift;
        // A score controls vibrato. Even without a score the gate can be
        // partly open or releasing. Keep the last breath's effort on the
        // moving folds until the next tick: restoring full pressure on a
        // knob edit would briefly narrow the ventricular slit. The original
        // pulse source takes pressure changes immediately.
        if self.score.size() == 0 {
            g.vibrato_depth = s.vibrato_depth;
            if s.tissue < 0.5 || self.ctrl_counter == 0 {
                g.effort = effort_at(s.pressure);
            }
        }
    }

    /// A snapped posture can open a cavity that trapped pressure even with the breath off.
    /// Discard that pressure and its filter history before the next attack. Leave an audible
    /// release, the voice clock, and the score alone.
    pub fn clear_idle_acoustics(&mut self) {
        if self.gate != 0.0 {
            return;
        }
        self.airway.net.reset();
        self.lung_flow = 0.0;
        self.lung_acc = 0.0;
        self.dec.clear_history();
        for filter in &mut self.radiation {
            filter.clear_history();
        }
        self.receiver.clear();
        self.receiver_live = false;
        self.last_flow = [0.; 2];
        self.right_dc = [0.; 2];
        self.dc_x = 0.0;
        self.dc_y = 0.0;
        self.lim_env = 0.0;
        self.lim_hold = 0;
    }

    /// Mono delivery. With two capsules this is the mean of the stereo recording.
    pub fn render(&mut self, out: &mut [f32]) {
        self.render_channels(out, None);
    }

    /// Two simultaneous capsules, or the exact same signal twice when dry.
    pub fn render_stereo(&mut self, left: &mut [f32], right: &mut [f32]) {
        assert_eq!(left.len(), right.len());
        self.render_channels(left, Some(right));
    }

    fn render_channels(&mut self, out: &mut [f32], mut right: Option<&mut [f32]>) {
        let m = self.m;
        let lungs = self.airway.lungs;
        let (lung_port, lung_excess, lung_coef) = (self.airway.lung_port, self.airway.lung_port_excess, self.airway.lung_port_coef);
        let sub_node = self.airway.trachea.last_node();
        let supra = self.airway.pharynx.first_node();
        let gp = self.airway.glottis_port;
        let n_ph = self.airway.n_ph;
        let n_or = self.airway.n_or;
        let ph_first = self.airway.pharynx.first_node();
        let or_first = self.airway.oral.first_node();
        // A run never spans a public render boundary or control update.
        // Between them only ports, pressure and flow change outside step().
        let frames = out.len();
        let mut run = self.airway.net.geometry_run(frames, self.ctrl_counter);
        for (i, o) in out.iter_mut().enumerate() {
            for _ in 0..m {
                if self.ctrl_counter <= 0 {
                    self.control();
                    run = self.airway.net.geometry_run(frames - i, self.ctrl_counter);
                }
                self.ctrl_counter -= 1;
                let net = &mut self.airway.net;
                self.p_lung_now += self.p_lung_step;
                // the port's resistance is for sound: below its corner the lungs give back what it
                // takes beyond the lower airways' own, a passive R_dc + R·s/(s + ωc)
                self.lung_flow += lung_coef * (net.u[lung_port] - self.lung_flow);
                self.lung_acc += net.u[lung_port];
                net.set_fixed_pressure(lungs, self.p_lung_now + lung_excess * self.lung_flow);
                let a = self.glottis.next_loaded(net.p[sub_node] - net.p[supra], net.p[supra], self.p_lung_now, net.u[gp]);
                net.set_port_area(gp, a);
                net.set_port_load(gp, self.glottis.port_load(GLOTTAL_ENTRANCE));
                if let Some([below, above]) = self.glottis.wall_flow() {
                    net.ext_flow[sub_node] += below;
                    net.ext_flow[supra] += above;
                }
                let y = net.step_in_run(&mut run);
                let spatial = self.receiver.active();
                if spatial {
                    for (k, id) in [self.airway.rad_lips, self.airway.rad_nose].into_iter().enumerate() {
                        let u = net.radiated_flow(id);
                        self.radiation[k].push((u - self.last_flow[k]) * self.fs);
                        self.last_flow[k] = u;
                    }
                }
                if self.dec.push(y) {
                    // output sample
                    // At 9 cm water even 6 dB of headroom leaves a resonant
                    // E5 /e/ pinned to the limiter. Recover another 3.9 dB:
                    // 1.94 from the input, 1.96 from the available peak range.
                    // Follow the smoothed source blend, never the note or vowel.
                    let natural = self.glottis.natural_mix();
                    let ceiling = 0.75 + 0.19 * natural;
                    let [left, r] = if spatial {
                        let lips = self.radiation[0].value;
                        let nose = self.radiation[1].value;
                        // The rest is the distributed wall radiation. The sum retains
                        // the original phase and level through the dry/wet transition.
                        self.receiver.process([lips, nose, self.dec.value - (lips + nose)])
                    } else {
                        [self.dec.value; 2]
                    };
                    let mut v = left * self.output_gain * (1.0 - 0.60 * natural);
                    // DC blocker
                    let hp = v - self.dc_x + self.dc_coef * self.dc_y;
                    self.dc_x = v;
                    self.dc_y = hp;
                    v = hp;
                    let mut vr = if spatial {
                        let x = r * self.output_gain * (1.0 - 0.60 * natural);
                        let y = x - self.right_dc[0] + self.dc_coef * self.right_dc[1];
                        self.right_dc = [x, y];
                        y
                    } else {
                        hp
                    };
                    // output limiter: a peak envelope held for longer than a glottal period, so a loud
                    // sung vowel is turned down by a steady gain instead of being squared off; only a
                    // rising level touches the soft clip
                    let av = v.abs().max(vr.abs());
                    if av >= self.lim_env {
                        self.lim_env = av;
                        self.lim_hold = self.lim_hold_n;
                    } else if self.lim_hold > 0 {
                        self.lim_hold -= 1;
                    } else {
                        self.lim_env *= self.lim_release;
                    }
                    if self.lim_env > ceiling {
                        let gain = ceiling / self.lim_env;
                        v *= gain;
                        vr *= gain;
                    }
                    let clip = |x: f64| if x.abs() > 0.95 {
                        js_sign(x) * (0.95 + 0.05 * tanh((x.abs() - 0.95) / 0.05))
                    } else {
                        x
                    };
                    v = clip(v);
                    vr = if spatial { clip(vr) } else { v };
                    if let Some(channel) = &mut right {
                        *o = v as f32;
                        channel[i] = vr as f32;
                    } else {
                        *o = if spatial { (v as f32 + vr as f32) * 0.5 } else { v as f32 };
                    }
                    self.out_acc += if spatial { (v * v + vr * vr) * 0.5 } else { v * v };
                    self.out_count += 1;
                    // glottal scope at output rate
                    // Keep sample positions, not just ring indices: two long periods
                    // can lap the ring and look like a much shorter interval.
                    let slot = self.scope_pos % SCOPE_LEN;
                    self.scope_area[slot] = a as f32;
                    self.scope_flow[slot] = net.u[gp] as f32;
                    let ph = self.glottis.cycle_phase();
                    if ph < self.last_phase {
                        self.cycle_starts[self.cycle_idx & 7] = self.scope_pos;
                        self.cycle_idx += 1;
                    }
                    self.last_phase = ph;
                    self.scope_pos = self.scope_pos.wrapping_add(1);
                }
                // decimated RMS accumulation for the pressure visualisation
                self.sub = self.sub.wrapping_add(1);
                if self.sub & 3 == 0 {
                    let p = &self.airway.net.p;
                    for k in 0..n_ph {
                        let v = p[ph_first + k];
                        self.rms_acc[k] += v * v;
                    }
                    for k in 0..n_or {
                        let v = p[or_first + k];
                        self.rms_acc[n_ph + k] += v * v;
                    }
                    self.rms_count += 1;
                }
            }
        }
    }

    /// Control-rate update: articulator dynamics, geometry → areas, breath, pitch.
    fn control(&mut self) {
        let dt = self.ctrl_every as f64 / self.fs;
        let t = self.clock;
        let mut breath_act = 0.0;
        let mut breath_val = 0.0;
        let mut fricative_gap = 0.0;
        let mut f0_target = self.source.f0;
        let mut register_goal = 0.0;
        let nat = clamp(self.source.natural, 0.0, 1.0);
        let mut posture = SingingPosture::default();
        // Use the last completed mechanical tick, never a microphone signal.
        let traction = if self.source.tissue >= 0.5 && self.source.lungs > 0. && nat > 0. {
            self.stage_motion()[5] * nat * self.source.lungs.min(1.)
        } else { 0. };
        let height = clamp(self.source.larynx_height + traction, -0.8, 0.8);
        if self.score.take_edit() {
            self.release.invalidate();
            self.prepared_breath = None;
        }
        if self.score.size() > 0 {
            let ring = clamp(self.artic.target.epilarynx, 0.0, 1.0);
            let motion = if self.source.tissue >= 0.5 { nat } else { 0.0 };
            self.score.blend_with(t, &mut self.blend, ring, |g, a| {
                self.release.weight(&self.score, &mut posture, g, a, motion, t)
            });
            if motion > 0.0 {
                posture.connect(&mut self.blend, &self.source, self.gate_target, self.score_glide <= SCORE_GLIDE);
                posture.shape(&mut self.blend, self.airway.body.scale, nat);
                posture.forte(&mut self.blend, self.source.pressure, nat, self.vowel_dynamics);
                posture.sense_breath(&self.blend, &self.source, self.gate_target, self.glottis.tissue_state(), self.phrase_cycles);
            }
            if nat > 0.0 {
                shape_swell(&mut self.blend, nat);
            }
            let b = &self.blend;
            // performer's base posture keeps a small say on keys the score controls
            self.artic.step_at_height(dt, Some(&b[..]), 0.05, height);
            let gp = &mut self.glottis.params;
            let k2 = self.airway.body.scale * self.airway.body.scale;
            let ab = b[ControlKey::ABDUCTION.index()];
            let ab_act = if ab.weight > 0.0 { js_min(1.0, ab.weight / 2.0) } else { 0.0 };
            gp.abduction = self.base_abduction + ab.value * ab_act * k2;
            let cl = b[ControlKey::CLOSURE.index()];
            gp.closure = js_max(self.base_closure, if cl.weight > 0.0 { cl.value * js_min(1.0, cl.weight / 2.0) } else { 0.0 });
            let br = b[ControlKey::BREATH.index()];
            if br.weight > 0.0 {
                breath_act = js_min(1.0, br.weight);
                breath_val = br.value;
                if self.source.tissue >= 0.5 && nat > 0.0 {
                    let (breath, opening) = posture.coordinate(b, &self.source, self.phrase_age, nat);
                    breath_val = breath;
                    gp.abduction = self.base_abduction + ab.value * ab_act * k2 * opening;
                    fricative_gap = posture.fricative_gap(ab, gp.abduction - self.base_abduction, nat);
                }
            }
            let vb = b[ControlKey::VIBRATO.index()];
            gp.vibrato_depth = if vb.weight > 0.0 { (self.source.vibrato_depth * 0.05 + vb.value * vb.weight) / (0.05 + vb.weight) } else { self.source.vibrato_depth };
            // the vibrato's rate multiplier blends bounded: no gesture is exactly ×1
            let vr = b[ControlKey::VIBRATO_RATE.index()];
            self.vibrato_rate_scale = if vr.weight > 0.0 { 1.0 + (js_max(0.0, vr.value) - 1.0) * js_min(1.0, vr.weight / 2.0) } else { 1.0 };
            gp.vibrato_rate = self.source.vibrato_rate * self.vibrato_rate_scale;
            // the register blends bounded, like the velum: no gesture is chest voice, exactly 0
            let rg = b[ControlKey::REGISTER.index()];
            register_goal = if rg.weight > 0.0 { clamp(rg.value, 0.0, 1.0) * js_min(1.0, rg.weight / 2.0) } else { 0.0 };
            let pf = b[ControlKey::F0.index()];
            if pf.weight > 0.0 {
                f0_target = (self.source.f0 * 0.02 + pf.value * pf.weight) / (0.02 + pf.weight);
                self.score_f0 = Some(f0_target);
            } else {
                self.score_f0 = None;
            }
            if js_trunc_i32(self.clock * 10.0) != js_trunc_i32((self.clock - dt) * 10.0) {
                self.score.prune(t - 0.2);
            }
        } else {
            self.artic.step_at_height(dt, None, 1.0, height);
            self.glottis.params.abduction = self.base_abduction;
            self.glottis.params.closure = self.base_closure;
            self.vibrato_rate_scale = 1.0;
            self.glottis.params.vibrato_rate = self.source.vibrato_rate;
            self.glottis.params.vibrato_depth = self.source.vibrato_depth;
            self.score_f0 = None;
        }
        self.clock += dt;
        // contact constraint on the frame computed anyway; re-apply only if a correction was made
        let mut x = self.artic.x;
        self.glottis.ventricular_rest = x.ventricular_area();
        if nat > 0.0 {
            let vw = nat * self.glottis.voicing;
            let d0 = self.tract_drift[0].step();
            let d1 = self.tract_drift[1].step();
            let d2 = self.tract_drift[2].step();
            if vw > 0.0 {
                x.jaw = js_max(0.0, x.jaw + 0.018 * vw * d0);
                x.tb_y += 0.015 * vw * d1;
                x.larynx += 0.022 * vw * d2;
            }
        }
        if self.live.up > 0.0 {
            x.larynx += STRAIN_LARYNX * self.live.up * self.glottis.voicing;
        }
        // The steady jet can develop when the folds no longer interrupt
        // it. Use the adduction gate's range in cm². The upper gain
        // was 8 dB, by estimate; against a singer's vowels it left
        // さ し つ じ 10-20 dB too loud over 2 kHz (hill-climb log).
        // A sealed stop still has no flow to generate noise.
        self.airway.steady_jet_scale = if nat > 0.0 && self.score_f0.is_some() {
            let g = &self.glottis.params;
            let spread = (g.abduction - self.base_abduction) * crate::math::lerp(1.0, g.inverse_area_scale, self.glottis.natural_mix());
            let released = smoothstep(0.08, 0.22, spread) * (1.0 - self.glottis.voicing);
            1.0 + 0.5 * self.glottis.natural_mix() * released
        } else {
            1.0
        };
        self.airway.adjust_pharynx(dt, clamp(self.source.pharynx_width, 0.75, 1.30));
        self.airway.apply(&x, dt);
        if self.enforce_contacts() {
            let mut corrected = self.artic.x;
            if self.source.tissue >= 0.5 && nat > 0.0 {
                // Contact projects the tongue only. Retain this step's larynx drift
                // and strain lift without feeding either back into the controller.
                corrected.larynx = x.larynx;
            }
            self.airway.reapply(&corrected);
        }
        self.airway.net.begin_block(self.ctrl_every);
        self.ctrl_counter = self.ctrl_every as i64;
        // breath: fast attack, slower release; a speaking score breathes on its own
        // a negative breath gesture (ingressive: inward K snares, gasps) overrides the performer's breath
        let score_breath = breath_val * breath_act;
        let gate_goal = if score_breath < 0.0 { score_breath } else { js_max(self.gate_target, score_breath) };
        // a score shapes its own breath ramps (beatbox hits end their breath abruptly, phrases end
        // into silence), including the moments just after its breath gesture has ended; the slow
        // release is for the performer's note-offs
        self.score_breath_hold = if breath_act > 0.0 { 0.15 } else { js_max(0.0, self.score_breath_hold - dt) };
        let attack = self.begin_phrase(gate_goal, dt);
        // begin_phrase resets the posterior gap. Transfer this much of
        // the scored opening, preserving the total air passage.
        self.glottis.params.posterior += fricative_gap;
        if posture.scored_pitch && gate_goal > LUNG_OFF && self.phrase_age < 0.180 {
            let body = self.airway.body;
            let (gap, back) = posture.adduction(&self.source, self.phrase_age, body.fold_length, body.scale);
            // An existing /s/, release or aspirated attack already parts
            // the processes. Never add another opening on top of it.
            let g = &mut self.glottis.params;
            let extra = self.base_abduction + gap - g.abduction;
            if extra > 0.0 && gap > 0.0 && g.closure <= self.base_closure {
                g.abduction += extra;
                g.posterior += extra * (back / gap);
            }
        }
        let tau = if gate_goal > self.gate {
            0.025 * (1.0 - 0.55 * attack) / posture.take_up(self.phrase_age)
        } else if self.score_breath_hold > 0.0 {
            0.02
        } else {
            0.07
        };
        self.gate += (gate_goal - self.gate) * (1.0 - exp(-dt / tau));
        // a breath let go decays toward zero for ever, and a denormal lung pressure makes denormals
        // of the whole airway (see `AirwayNetwork::flush_tiny`): nothing is nothing
        crate::airway::network::tiny(&mut self.gate);
        // A silent count-in may span many host blocks. From the first
        // breath onward, preserve even sound still travelling to the mic.
        self.receiver_live |= self.gate != 0.0;
        self.glottis.flush_tiny();
        crate::airway::network::tiny(&mut self.dc_x);
        crate::airway::network::tiny(&mut self.dc_y);
        for x in self.right_dc.iter_mut().chain(&mut self.last_flow) {
            crate::airway::network::tiny(x);
        }
        crate::airway::network::tiny(&mut self.lim_env);
        crate::airway::network::tiny(&mut self.lung_flow);
        // The two margins still vibrate freely. Relax only the part of
        // posterior closure that the natural source supplies under pressure.
        let stretch = f0_target * self.airway.body.fold_length;
        let relief = posture.closure_relief(&self.source, stretch, breath_val, self.phrase_age);
        // Recruitment changes over several cycles. The tissue solver
        // slews the resulting mass to its target without resetting phase.
        let goal = posture.upper_unloading(&self.source, stretch, score_breath, self.phrase_age);
        let delta = goal - self.upper_unloading;
        let unloading = if delta.abs() < 1e-7 { goal } else { self.upper_unloading + dt / (0.025 + dt) * delta };
        self.set_fold_load(relief, unloading);
        let tilt = self.fold_preparation.step(&posture, &self.source, self.glottis.tissue_state(), self.phrase_age, dt);
        // the lungs: what the breath delivers of the pressure asked for, by the air left (off: all of it)
        let lungs = if self.source.lungs > 0.0 {
            let pitch = if posture.scored_pitch { self.score_f0 } else { None };
            let drive = if self.fold_preparation.active() {
                // Compare against the unattenuated breath target, before the score's
                // opening ramp. A stronger pedal already supplies part of the rise.
                // Never turn silence or an inward breath into a preparation cue.
                let level = if breath_val > 0.0 { js_max(breath_val, self.gate_target) } else { breath_val };
                let available = level * (1.0 + NAT_BREATH_DRIFT * nat * self.breath_wander);
                posture.abdominal_drive(&self.score, &mut self.prepared_breath, available, self.phrase_age, &self.fold_preparation)
            } else {
                0.0
            };
            self.breathe(gate_goal, pitch, drive, dt)
        } else {
            self.lungs_off()
        };
        let lungs = if self.source.strain > 0.0 || self.source.raw > 0.0 { Some(lungs.unwrap_or(1.0) * self.living(gate_goal, dt)) } else { self.at_ease(lungs) };
        // the vibrato's pulse: the breath swings with the pitch (in phase), so the effort does too
        let swing = self.glottis.vibrato_swing();
        let pulse = if swing != 0.0 { 1.0 + VIB_LUNG * self.glottis.params.vibrato_pulse * swing } else { 1.0 };
        let lungs = if swing != 0.0 { Some(lungs.unwrap_or(1.0) * pulse) } else { lungs };
        let lungs = if nat > 0.0 {
            let bd = clamp(self.breath_drift.step(), -2.0, 2.0);
            self.breath_wander += (bd - self.breath_wander) * (1.0 - exp(-dt / NAT_BREATH_TAU));
            Some(lungs.unwrap_or(1.0) * (1.0 + NAT_BREATH_DRIFT * nat * self.breath_wander))
        } else {
            lungs
        };
        self.p_lung = match lungs {
            Some(f) => self.source.pressure * CM_H2O * self.gate * f,
            None => self.source.pressure * CM_H2O * self.gate,
        };
        // Keep the same dipole while the gain decays on leaving Sing. A switch to
        // branch zero used to move the remaining noise to the wrong air passage.
        let gain = nat * NAT_VOICED_TURB * self.glottis.voicing * js_max(0.0, self.p_lung);
        let gp = self.airway.glottis_port;
        let fwd = self.airway.branch_of(self.airway.pharynx, 1);
        let bwd = self.airway.branch_of(self.airway.trachea, self.airway.trachea.n as isize - 2);
        self.airway.net.set_voiced_turbulence(gp, fwd, bwd, gain);
        if self.p_lung == 0.0 {
            crate::airway::network::tiny(&mut self.p_lung_now);
        }
        self.draw_breath(dt);
        self.p_lung_step = (self.p_lung - self.p_lung_now) / self.ctrl_every as f64;
        // vocal effort follows the pressure actually applied: a harder breath (a louder sung note)
        // gives wider, sharper-closing pulses, as in real phonation, not just more flow
        self.glottis.params.effort = effort_at(match lungs {
            Some(f) => self.source.pressure * self.gate * f,
            None => self.source.pressure * self.gate,
        });
        // the register glides (a leap across the break is a quick slide of the pulse's shape, not a
        // click); left alone at 0, so a voice that never sings head voice is untouched
        // In mixed singing, carry some of the thicker edge up through
        // the break while the air supports it. A diminuendo on the *same*
        // high note lets it thin again. Falsetto and a crack still win.
        if self.source.chest > 0.0 && register_goal > 0.0 {
            let support = smoothstep(0.32, 0.72, self.glottis.params.effort);
            register_goal *= 1.0 - 0.85 * clamp(self.source.chest, 0.0, 1.0) * support;
        }
        let register_goal = js_max(register_goal, clamp(self.source.falsetto, 0.0, 1.0));
        let register_goal = if self.live.crack > 0.0 { js_max(register_goal, 0.9) } else { register_goal };
        if register_goal != 0.0 || self.register != 0.0 {
            self.register += (register_goal - self.register) * (1.0 - exp(-dt / REGISTER_TAU));
            crate::airway::network::tiny(&mut self.register);
            if self.register < 1e-9 && register_goal == 0.0 {
                self.register = 0.0;
            }
            self.glottis.params.register = self.register;
        }
        // pitch glide: scored notes start with a time constant of at least 30 ms. Unscored pitch
        // follows source.glide; pitch bend uses bend_glide if set, else 30 ms when scored and
        // source.glide otherwise
        let g = if self.score_f0.is_some() { js_max(SCORE_GLIDE, self.score_glide) } else { js_max(0.002, self.source.glide) };
        // Set tension before phonation. Otherwise the glide from the idle
        // pitch is heard as an unintended scoop (two semitones on A4).
        // Allow four time constants in the first 30 ms of preparation.
        // Fade back to normal before the folds sound, and honour long glides.
        let g = if nat > 0.0 && self.score_f0.is_some() && g == SCORE_GLIDE {
            let silent = 1.0 - smoothstep(0.0, 0.2, js_max(self.gate.abs(), self.glottis.voicing));
            g * (1.0 - 0.75 * nat * silent)
        } else {
            g
        };
        // The elastic folds take time to respond to a change in tension.
        // A singer can start relaxing them faster on a descent than
        // tightening them on a rise. Leave small corrections, note entry
        // and any requested longer portamento alone.
        let g = if self.source.tissue >= 0.5 && nat > 0.0 && self.score_f0.is_some() && self.score_glide <= SCORE_GLIDE {
            let change = f0_target / self.f0 - 1.0;
            let response = if change > 0.0 { 0.125 } else { 0.26 };
            g * (1.0 - response * nat * self.glottis.voicing * smoothstep(0.008, 0.057, change.abs()))
        } else {
            g
        };
        self.f0 *= pow(f0_target / self.f0, 1.0 - exp(-dt / g));
        let gb = match self.bend_glide {
            Some(b) => js_max(0.002, b),
            None if self.score_f0.is_some() => SCORE_GLIDE,
            None => js_max(0.002, self.source.glide),
        };
        if self.bend != 1.0 || self.bend_sm != 1.0 {
            self.bend_sm *= pow(self.bend / self.bend_sm, 1.0 - exp(-dt / gb));
        }
        self.glottis.params.f0 = self.f0 * self.bend_sm;
        self.glottis.pressure_stretch = 0.0;
        if posture.hold == 0.0 && !self.fold_preparation.active() {
            self.prepared_breath = None;
        }
        // Pressure stretches the vibrating folds. Use the low end of
        // Titze's 2–6 Hz/cm H₂O (1989, doi:10.1121/1.397562), bounded to
        // about 31 cents even on a bass attack. Keep the scored target
        // independent so the displacement cannot accumulate across notes.
        // For the mechanical folds this is the motor target: otherwise
        // tension feedback erases the pitch contour of the breath.
        if nat > 0.0 && self.source.pressure > 0.0 && self.score_f0.is_some() {
            // The singer already commanded this oscillation in tension.
            // The full pressure wave acts on the tissue through the airway.
            // Counting its deliberate swing again as a new motor target
            // makes a scored bass note wobble more than the same live pitch.
            let pressure = if self.source.tissue >= 0.5 && pulse != 1.0 { self.p_lung / pulse } else { self.p_lung };
            let change = pressure / CM_H2O - self.source.pressure;
            let bound = 0.018 * self.glottis.params.f0;
            let lift = clamp(2.0 * change, -bound, bound);
            let prepared = posture.prepare(&self.score, &mut self.prepared_breath, self.source.pressure, bound);
            let recruited = if self.fold_preparation.active() {
                js_min(bound * 0.5, self.wall.prepared(self.source.pressure) * clamp(self.source.lungs, 0.0, 1.0))
            } else {
                0.0
            };
            // Compensation for the same planned pressure passes from
            // the attack to the sustained note without adding it twice.
            let shift = nat * clamp(lift - js_max(prepared, recruited), -bound, bound);
            // The reflex senses the residual stretch, in cents to first
            // order (1200 / ln 2). It never sees the requested melody.
            self.glottis.pressure_stretch = posture.hold * shift * 1731.2 / js_max(self.glottis.params.f0, 36.0);
            self.glottis.params.f0 += shift;
            if self.source.tissue >= 0.5 {
                let g = &mut self.glottis.params;
                let settle = smoothstep(0.200, 0.065, self.phrase_age);
                g.f0 *= 1.0 - nat * (0.009 + 0.006 * g.thick) * settle;
                g.f0 *= 1.0 + nat * (tilt - 1.0);
            }
        }
        // smoothed mean flow per tract node (for particle speeds)
        let a = 1.0 - exp(-dt / 0.03);
        let n_ph = self.airway.n_ph;
        for k in 0..n_ph + self.airway.n_or {
            let br = if k < n_ph { self.airway.branch_of(self.airway.pharynx, k as isize) } else { self.airway.branch_of(self.airway.oral, (k - n_ph) as isize) };
            self.flow_sm[k] += a * (self.airway.net.u[br] - self.flow_sm[k]);
            crate::airway::network::tiny(&mut self.flow_sm[k]);
        }
    }

    /// Coordinate adduction with rising pressure. A soft onset exhales
    /// briefly through a narrowing gap. A firm one holds the folds together
    /// for the first few milliseconds and releases them into rising pressure.
    /// The timing and aperture are model choices. Return the extra drive
    /// for the pressure ramp. The score has already set this step's posture.
    fn begin_phrase(&mut self, goal: f64, dt: f64) -> f64 {
        const END: f64 = 0.090;
        self.glottis.params.posterior = self.base_posterior;
        if self.gate < LUNG_OFF && goal < LUNG_OFF {
            self.phrase_age = 0.0;
            self.phrase_cycles = self.glottis.tissue_state().cycles;
            return 0.0;
        }
        let t = self.phrase_age;
        self.phrase_age = js_min(0.420, t + dt);
        if t >= END || self.source.onset == 0.0 || goal < LUNG_OFF || self.source.pressure <= 0.0 || !self.source.voiced {
            return 0.0;
        }
        let g = &mut self.glottis.params;
        let amount = clamp(self.source.onset, -1.0, 1.0);
        if amount < 0.0 {
            let k = self.airway.body.scale;
            let gap = -amount * 0.23 * k * k * smoothstep(END, 0.012, t);
            // Do not add the gap on top of an already open [s] or [h].
            let total = js_max(g.abduction, self.base_abduction + gap);
            // For a gently aspirated attack the anterior edge can already
            // vibrate while the arytenoids are closing. At full aspiration
            // the whole length parts. Leave an ongoing consonant alone.
            g.posterior += 0.85 * (1.0 + amount) * (total - g.abduction);
            g.abduction = total;
            0.0
        } else if g.abduction <= self.base_abduction {
            g.closure = js_max(g.closure, 0.9 * amount * smoothstep(0.026, 0.009, t));
            amount * smoothstep(END, 0.032, t)
        } else {
            0.0
        }
    }

    /// The air in the lungs now: 0 (residual volume) … 1 (vital capacity); 1 while `lungs` is off.
    pub fn lung_volume(&self) -> f64 {
        if self.source.lungs > 0.0 { self.lung_volume } else { 1.0 }
    }

    /// Signed changes relative to relaxed volume, rib cage then abdomen
    /// (fractions of vital capacity), inspiratory check and pre-mix pressure trim
    /// (cm H₂O). All zero with the mechanical respiratory drive off.
    pub fn breath_motion(&self) -> [f64; 4] {
        self.wall.motion()
    }

    /// Centre of pressure forward from the ankle, rib expansion, cranial anterior/posterior
    /// diaphragm and abdominal displacement (m), transmitted height (cm), pressure change
    /// (cm H₂O before gating) and combined hallux normal reaction (N).
    pub fn stage_motion(&self) -> [f64; 8] {
        self.wall.body.as_ref().map_or([0.; 8], |b| b.readings())
    }

    pub fn body_balance(&self) -> super::body::Balance {
        self.wall.body.as_ref().map_or_else(Default::default, |b| b.balance())
    }

    pub fn body_loads(&self) -> impl Iterator<Item = super::body::BodyLoad> + '_ {
        self.wall.body.iter().flat_map(|b| b.loads())
    }

    /// Bottomless lungs (`lungs` 0): the state waits full, so switching them on starts a phrase
    /// with a full breath.
    fn lungs_off(&mut self) -> Option<f64> {
        self.wall.clear();
        self.lung_volume = LUNG_FULL;
        self.lung_acc = 0.0;
        self.lung_off = 0.0;
        // No plan_breath countdown while the lungs are off. Let draw_breath ease
        // the suction and the opening away even if we left Sing in mid-breath.
        (self.live.left, self.live.drawn, self.live.waiting) = (0.0, false, false);
        None
    }

    /// One control step of the lungs (`lungs` > 0): spend the air the lung port let out over the
    /// block (an ingressive breath's inflow puts it back), take a silent breath while the breath has
    /// been off for longer than a reaction time (the faster the emptier, [`LUNG_INHALE_DEEP`]), and return the share of the asked-for pressure the
    /// breath delivers: all of it above [`LUNG_KNEE`], falling smoothly to none as the lungs empty,
    /// times the recoil the muscles fail to cancel (`lung_support` < 1).
    fn breathe(&mut self, gate_goal: f64, pitch: Option<f64>, drive: f64, dt: f64) -> Option<f64> {
        let k = self.airway.body.scale;
        let k3 = k * k * k;
        let vc = LUNG_VC * k3 / js_min(1.0, self.source.lungs);
        let flow = self.lung_acc / self.ctrl_every as f64;
        self.lung_acc = 0.0;
        let mut v = self.lung_volume - flow * dt / vc;
        // breathing in: the breath off (not ingressive) for longer than a reaction time
        self.lung_off = if (0.0..LUNG_OFF).contains(&gate_goal) { js_min(1.0, self.lung_off + dt) } else { 0.0 };
        self.plan_breath(dt);
        if self.lung_off > LUNG_REACTION && v < LUNG_FULL && !self.live.waiting {
            let deep = 1.0 + (LUNG_INHALE_DEEP - 1.0) * smoothstep(LUNG_DEEP_FROM, LUNG_DEEP_AT, v);
            // (what a drawn breath already brought in through the folds is part of it)
            let drawn = js_max(0.0, -flow) / vc;
            v += js_max(0.0, js_min(deep * LUNG_INHALE * k3 / vc, (LUNG_FULL - v) / LUNG_INHALE_TAU) - drawn) * dt;
        }
        // (a breath drawn through the folds stops at a full one)
        v = clamp(v, 0.0, if flow < 0.0 && self.live.inhaling > 0.0 { js_max(LUNG_FULL, self.lung_volume) } else { 1.0 });
        crate::airway::network::tiny(&mut v);
        self.lung_volume = v;
        let x = 1.0 - js_min(1.0, v / LUNG_KNEE);
        let can = 1.0 - x * x;
        Some(can * self.wall.supply(&self.source, v, self.gate, pitch, drive, dt))
    }

    /// One control step of a voice with `strain` or `raw`: where the note lies against the range, and how hoarse the folds
    /// are now. Sets the folds' `hoarse`, `press` and leak, and returns the share of the breath it leaves.
    fn living(&mut self, gate_goal: f64, dt: f64) -> f64 {
        let (raw, strain) = (clamp(self.source.raw, 0.0, 1.0), clamp(self.source.strain, 0.0, 1.0));
        let (low, high) = self.airway.body.range;
        // Follow the bend as sung, including its glide, before vibrato or the
        // pitch change caused by the extra pressure of the strain itself.
        let note = crate::math::hz_to_midi(js_max(20.0, self.f0 * self.bend_sm));
        let up = strain * smoothstep(high - 1.0, high + STRAIN_REACH, note);
        let down = strain * smoothstep(low + 1.0, low - STRAIN_REACH, note);
        let l = &mut self.live;
        // (the pitch glides, so these do)
        (l.up, l.down) = (up, down);
        // a phrase starts when the breath comes back: how rough, chance decides
        if self.gate < LUNG_OFF && l.voiced > 0.0 {
            l.finish_voicing();
        } else if self.glottis.voicing > 0.5 {
            l.voiced = js_min(10.0, l.voiced + dt);
        }
        let start = if l.voiced < 0.5 { l.start * exp(-l.voiced / RAW_START) } else { 0.0 };
        let end = if gate_goal < self.gate { 1.0 - js_min(1.0, self.gate) } else { 0.0 };
        let patch = smoothstep(0.6, 2.2, l.patches.step());
        let short = if self.source.lungs > 0.0 { smoothstep(RAW_SHORT.0, RAW_SHORT.1, self.lung_volume) } else { 0.0 };
        let goal = raw * (RAW_ALWAYS.0 + RAW_ALWAYS.1 * raw + 0.4 * patch + start + 0.9 * end + 0.8 * short) + (0.35 * up + 0.3 * down) * (0.3 + 0.7 * raw);
        l.hoarse += (clamp(goal, 0.0, 1.0) - l.hoarse) * (1.0 - exp(-dt / 0.015));
        crate::airway::network::tiny(&mut l.hoarse);
        // past the top, and pushed: the chest register gives way for a moment
        l.rest = js_max(0.0, l.rest - dt);
        l.crack = js_max(0.0, l.crack - dt);
        let risk = up * raw;
        if risk > CRACK_FROM && l.rest == 0.0 && self.glottis.voicing > 0.5 && l.rng.next() < CRACK_RATE * (risk - CRACK_FROM) * dt {
            l.crack = 0.05 + 0.07 * l.rng.next();
            l.rest = 1.0;
        }
        let k2 = self.airway.body.scale * self.airway.body.scale;
        let g = &mut self.glottis.params;
        g.hoarse = l.hoarse;
        self.airway.aspiration_scale = self.base_aspiration * (1.0 + HOARSE_NOISE * l.hoarse);
        g.press = up - 0.6 * down;
        g.chink = self.base_chink + l.extra_gap(k2);
        1.0 + STRAIN_BREATH * (up - down) - HOARSE_BREATH * l.hoarse
    }

    /// Neither: the folds as the source has them.
    fn at_ease(&mut self, lungs: Option<f64>) -> Option<f64> {
        let l = &mut self.live;
        if l.hoarse != 0.0 || l.up != 0.0 || l.down != 0.0 || l.crack != 0.0 {
            (l.hoarse, l.up, l.down, l.crack) = (0.0, 0.0, 0.0, 0.0);
            let g = &mut self.glottis.params;
            (g.hoarse, g.press, g.chink) = (0.0, 0.0, self.base_chink);
            self.airway.aspiration_scale = self.base_aspiration;
        }
        lungs
    }

    /// Where the breath in between phrases stands, before the lungs take their air: a singer waits, and draws it just
    /// before the next entry, as long as the last phrase calls for. With no next entry in sight (the end of a song, live
    /// keys), or no time for it and no need (between short notes), the lungs fill unheard, as without `inhale`.
    fn plan_breath(&mut self, dt: f64) {
        let l = &mut self.live;
        l.waiting = false;
        if self.lung_off == 0.0 {
            (l.drawn, l.left) = (false, 0.0);
            return;
        }
        if clamp(self.source.inhale, 0.0, 1.0) == 0.0 || self.score.size() == 0 {
            l.left = 0.0;
            return;
        }
        l.left = js_max(0.0, l.left - dt);
        if l.drawn {
            return;
        }
        let Some(next) = self.score.next_breath(self.clock) else { return };
        let need = js_max(0.0, LUNG_FULL - self.lung_volume);
        let time = INHALE_TIME.0 + INHALE_TIME.1 * need;
        let room = next - self.clock - INHALE_BEFORE;
        if self.lung_off <= LUNG_REACTION || room > time {
            l.waiting = true;
        } else {
            // The gate can lag a quiet release by more than the lung
            // reaction time. Once vibration has stopped, prepare the
            // next onset before drawing the intake depth from the same RNG.
            if self.glottis.voicing <= 0.5 && (self.source.raw > 0.0 || self.source.strain > 0.0) {
                l.finish_voicing();
            }
            l.drawn = true;
            l.left = if room < INHALE_LEAST && need < INHALE_NEED { 0.0 } else { js_max(0.0, room) };
            l.depth = 0.75 + 0.5 * smoothstep(0.0, 0.4, need) + 0.25 * (l.rng.next() - 0.5);
        }
    }

    /// The breath in, through open folds and heard (`inhale`).
    fn draw_breath(&mut self, dt: f64) {
        let l = &mut self.live;
        // Ease the inspiratory muscles in advance of the next entry.
        // Switching straight from full suction to the fast release
        // excited a low pop at the end of each intake.
        let goal = if l.left <= 0.0 {
            0.0
        } else if self.source.tissue >= 0.5 {
            l.depth * smoothstep(0.0, 0.055, l.left)
        } else {
            l.depth
        };
        if goal == 0.0 && l.inhaling == 0.0 {
            return;
        }
        l.inhaling += (goal - l.inhaling) * (1.0 - exp(-dt / if goal > l.inhaling { INHALE_TAU.0 } else { INHALE_TAU.1 }));
        if l.inhaling < 1e-4 && goal == 0.0 {
            l.inhaling = 0.0;
        }
        let k = self.airway.body.scale;
        self.p_lung -= INHALE_PRESSURE * CM_H2O * l.inhaling;
        self.glottis.params.abduction += INHALE_GAP * k * k * js_min(1.0, l.inhaling);
        self.airway.aspiration_scale = l.aspiration(self.base_aspiration, k, self.source.inhale);
        self.airway.aspiration_hz = ASPIRATION_HZ + (INHALE_HZ - ASPIRATION_HZ) * js_min(1.0, l.inhaling);
    }

    /// Contact constraint: articulators cannot travel into the palate. Beyond `max_penetration` of
    /// tissue compression, the tongue tip/body is projected back along the contact normal and its
    /// inward velocity removed (inelastic). Keeps held closures still (no air pumping), makes
    /// releases start at the surface, and keeps the drawn anatomy physical.
    fn enforce_contacts(&mut self) -> bool {
        let tract = &self.airway.tract;
        let k = tract.scale();
        let lim = -self.max_penetration * k;
        let fix = |artic: &mut ArticulatorBank, d: f64, n: Vec2, kx: ArticKey, ky: ArticKey| -> bool {
            if !(d < lim) {
                return false;
            }
            let depth = lim - d; // > 0, body cm
            // body → template displacement (oral x is compressed by 0.86 in the template map)
            let sx = (if artic.x.get(kx) > 0.5 { 1.0 / 0.86 } else { 1.0 }) / k;
            let sy = 1.0 / k;
            *artic.x.get_mut(kx) += n.x * depth * sx;
            *artic.x.get_mut(ky) += n.y * depth * sy;
            let (ix, iy) = (kx.index(), ky.index());
            let vn = artic.v[ix] * n.x / sx + artic.v[iy] * n.y / sy; // normal velocity (body units)
            if vn < 0.0 {
                artic.v[ix] -= vn * n.x * sx;
                artic.v[iy] -= vn * n.y * sy;
            }
            true
        };
        let (ct, ctn, cb, cbn) = (tract.contact_tip, tract.contact_tip_n, tract.contact_body, tract.contact_body_n);
        let mut changed = fix(&mut self.artic, ct, ctn, ArticKey::TtX, ArticKey::TtY);
        // the tongue body's values are in the jaw's frame (the jaw carries it): push it back in the
        // head frame, where the contact normal is, then turn the position and velocity back
        let jaw = self.artic.x.jaw;
        let ang = tongue_carry_angle(jaw);
        if ang == 0.0 {
            changed |= fix(&mut self.artic, cb, cbn, ArticKey::TbX, ArticKey::TbY);
        } else if cb < lim {
            let (s, c) = (sin(ang), cos(ang));
            let (ix, iy) = (ArticKey::TbX.index(), ArticKey::TbY.index());
            let head = tongue_body_in_head(jaw, self.artic.x.tb_x, self.artic.x.tb_y);
            let (vx, vy) = (self.artic.v[ix], self.artic.v[iy]);
            (self.artic.x.tb_x, self.artic.x.tb_y) = (head.x, head.y);
            (self.artic.v[ix], self.artic.v[iy]) = (vx * c - vy * s, vx * s + vy * c);
            changed |= fix(&mut self.artic, cb, cbn, ArticKey::TbX, ArticKey::TbY);
            let back = tongue_body_in_jaw(jaw, self.artic.x.tb_x, self.artic.x.tb_y);
            let (hx, hy) = (self.artic.v[ix], self.artic.v[iy]);
            (self.artic.x.tb_x, self.artic.x.tb_y) = (back.x, back.y);
            (self.artic.v[ix], self.artic.v[iy]) = (hx * c + hy * s, -hx * s + hy * c);
        }
        changed
    }

    /// How many of the voice's decaying states are denormal numbers (for tests: none should be;
    /// see `AirwayNetwork::flush_tiny`).
    pub fn denormal_states(&self) -> usize {
        use crate::airway::network::is_denormal;
        let own = [self.gate, self.dc_x, self.dc_y, self.lim_env, self.p_lung_now, self.lung_flow, self.lung_volume, self.lung_acc];
        let artic = ArticKey::ALL.iter().filter(|k| is_denormal(self.artic.x.get(**k))).count() + self.artic.v.iter().filter(|v| is_denormal(**v)).count();
        self.receiver.denormals() + self.right_dc.iter().chain(&self.last_flow).filter(|x| is_denormal(**x)).count()
            + self.wall.denormals() + self.airway.net.denormal_states() + self.glottis.denormal_states() + own.iter().filter(|x| is_denormal(**x)).count() + self.flow_sm.iter().filter(|x| is_denormal(**x)).count() + artic
    }

    /// Fill a telemetry snapshot and reset the accumulators.
    pub fn telemetry(&mut self, out: &mut VoiceTelemetry) {
        let n_t = self.airway.n_ph + self.airway.n_or;
        out.artic.clear();
        out.artic.extend(ArticKey::ALL.iter().map(|k| self.artic.x.get(*k) as f32));
        debug_assert_eq!(out.artic.len(), N_ARTIC);
        let c = js_max(1.0, self.rms_count as f64);
        out.pressure_rms.clear();
        out.pressure_rms.extend((0..n_t).map(|k| sqrt(self.rms_acc[k] / c) as f32));
        self.rms_acc.fill(0.0);
        self.rms_count = 0;
        // Show the latest two complete cycles. At high device rates a bass
        // note may only fit once: replay that period twice at the same scale.
        let mut start = self.scope_pos.wrapping_sub(1024);
        let mut len = 1024;
        let mut repeat = false;
        if self.cycle_idx >= 2 && self.glottis.voicing > 0.2 {
            let end = self.cycle_starts[(self.cycle_idx - 1) & 7];
            for cycles in [2, 1] {
                if self.cycle_idx <= cycles {
                    continue;
                }
                let from = self.cycle_starts[(self.cycle_idx - 1 - cycles) & 7];
                let span = end.wrapping_sub(from);
                // With one cycle, its oldest samples can be replaced by
                // the current cycle only while its start is still present.
                let oldest = if cycles == 1 { end } else { from };
                if span > 8 && span <= SCOPE_LEN && self.scope_pos.wrapping_sub(oldest) <= SCOPE_LEN {
                    start = from;
                    len = span;
                    repeat = cycles == 1;
                    break;
                }
            }
        }
        out.glottal_area.clear();
        out.glottal_flow.clear();
        for i in 0..SCOPE_POINTS {
            let phase = if repeat { (2 * i) % SCOPE_POINTS } else { i };
            let mut sample = start.wrapping_add(phase * len / SCOPE_POINTS);
            // If the current cycle overwrote part of the previous one, use
            // the new sample at the same phase, keeping area and flow paired.
            if self.scope_pos.wrapping_sub(sample) > SCOPE_LEN {
                sample = sample.wrapping_add(len);
            }
            let idx = sample % SCOPE_LEN;
            out.glottal_area.push(self.scope_area[idx]);
            out.glottal_flow.push(self.scope_flow[idx]);
        }
        let mut noise_level = 0.0;
        let mut noise_node = -1i32;
        for s in self.airway.net.noise_sources() {
            if s.level > noise_level {
                noise_level = s.level;
                noise_node = s.src as i32;
            }
        }
        let out_rms = sqrt(self.out_acc / js_max(1.0, self.out_count as f64));
        self.out_acc = 0.0;
        self.out_count = 0;
        out.ph_areas.clear();
        out.ph_areas.extend(self.airway.ph_areas.iter().map(|x| *x as f32));
        out.or_areas.clear();
        out.or_areas.extend(self.airway.or_areas.iter().map(|x| *x as f32));
        out.ph_len = self.airway.ph_len;
        out.or_len = self.airway.or_len;
        out.flow.clear();
        out.flow.extend(self.flow_sm.iter().map(|x| *x as f32));
        out.velum_port = self.airway.frame.as_ref().map_or(0.0, |f| f.velum_port);
        out.f0 = self.glottis.f0_now;
        out.voicing = self.glottis.voicing;
        out.p_lung = self.p_lung_now / CM_H2O; // the pressure applied, not the ramp's target
        out.out_rms = out_rms;
        out.noise_level = noise_level;
        out.noise_node = noise_node;
        out.gate = self.gate;
        out.clock = self.clock;
        out.lung_volume = self.lung_volume();
        out.active.clear();
        // room for every label it can hold, so the first labelled gesture does not allocate
        out.active.reserve(4);
        for g in self.score.active_at(self.clock) {
            if out.active.len() == 4 {
                break;
            }
            if let Some(l) = g.label
                && !l.is_empty()
                && l.as_str() != "breath"
                && l.as_str() != "pitch"
            {
                out.active.push(l);
            }
        }
        let _ = n_t;
    }
}

#[cfg(test)]
mod attack_tests {
    use super::*;
    use crate::control::score::Targets;
    use crate::phonetics::sing::ENTRY_INTONATION;

    #[test]
    fn a_quiet_release_cannot_swap_intake_depth_with_the_next_attack() {
        // The sung vowel is already silent. Its gate can take a few ms
        // longer than the lung reaction time to fall through LUNG_OFF.
        let pair = |gate: f64, pressure: f64, next: f64| {
            let mut v = HumanVoice::new(48000.0, BODY_FEMALE, 2);
            v.set_source(&SourcePatch {
                pressure: Some(pressure), natural: Some(1.0), lungs: Some(1.0), lung_support: Some(0.45),
                tissue: Some(1.0), inhale: Some(1.0), raw: Some(0.3), ..SourcePatch::NONE
            });
            let air = Targets::default().with(ControlKey::BREATH, 1.0);
            v.schedule(&[Gesture::new(next, 0.5, 0.02, 0.03, 2.0, air).label("breath")]);
            v.live.voiced = 0.19;
            v.gate = gate;
            v.living(0.0, 0.001);
            v.lung_off = LUNG_REACTION + 0.001;
            v.plan_breath(0.001);
            assert!(v.live.drawn);
            assert_eq!(v.live.left > 0.0, next == 0.2);
            v.gate = 0.0;
            v.living(0.0, 0.001);
            (v.live.start, v.live.depth)
        };
        // Even a short rest that needs no audible breath consumes
        // the depth draw. The pressure band must not reorder the pair.
        for next in [0.2, 0.1] {
            let expected = pair(0.014, 6.5, next);
            for pressure in [4.5, 4.500001, 6.5, 8.999999, 9.0, 12.0] {
                assert_eq!(pair(0.024, pressure, next), expected, "{pressure} at {next}");
            }
        }
    }

    #[test]
    fn changing_the_material_keeps_recruitment_but_bypassing_the_singer_clears_it() {
        let mut v = HumanVoice::new(48000.0, BODY_FEMALE, 2);
        v.set_source(&SourcePatch {
            pressure: Some(6.5), natural: Some(1.0), lungs: Some(1.0), lung_support: Some(0.85),
            tissue: Some(1.0), ..SourcePatch::NONE
        });
        let gap = v.glottis.params.closed_gap;
        v.set_fold_load(0.5, 0.12);
        v.set_source(&SourcePatch { upper_mass: Some(0.85), ..SourcePatch::NONE });
        assert_eq!(v.glottis.params.closed_gap, 0.5 * gap);
        assert_eq!(v.upper_unloading, 0.12);
        for patch in [
            SourcePatch { pressure: Some(9.0), ..SourcePatch::NONE },
            SourcePatch { lungs: Some(0.0), ..SourcePatch::NONE },
            SourcePatch { natural: Some(0.0), ..SourcePatch::NONE },
            SourcePatch { tissue: Some(0.0), ..SourcePatch::NONE },
        ] {
            let mut off = v.clone();
            off.set_source(&patch);
            assert_eq!(off.upper_unloading, 0.0);
            assert_eq!(off.glottis.params.closed_gap, gap);
            assert_eq!(off.source.upper_mass, 0.85);
        }
        let mut live = v.clone();
        live.set_gate(1.0);
        v.cancel_score();
        for voice in [&live, &v] {
            assert_eq!(voice.upper_unloading, 0.0);
            assert_eq!(voice.glottis.params.closed_gap, gap);
        }
    }

    #[test]
    fn a_manual_breath_that_already_covers_the_swell_needs_no_extra_abdominal_drive() {
        let recruitment = |gate: f64| {
            let mut v = HumanVoice::new(48000.0, BODY_FEMALE, 2);
            v.set_source(&SourcePatch {
                natural: Some(1.0), lungs: Some(1.0), lung_support: Some(0.85), tissue: Some(1.0),
                ..SourcePatch::NONE
            });
            v.set_gate(gate);
            let pitch = |hz| Targets::default().with(ControlKey::F0, hz);
            let air = |level| Targets::default().with(ControlKey::BREATH, level);
            v.schedule(&[
                Gesture::new(0.0, 1.4, 0.06, 0.06, 6.0, pitch(260.0)).label("pitch"),
                Gesture::new(0.0, 0.0, ENTRY_INTONATION.0, ENTRY_INTONATION.1, 6.0, pitch(255.0)).label("intonation"),
                Gesture::new(0.0, 0.3, 0.03, 0.2, 1.0, air(0.9)).label("breath"),
                Gesture::new(0.5, 1.4, 0.2, 0.03, 1.0, air(1.2)).label("breath"),
            ]);
            v.render(&mut [0.0; 3200]);
            assert!(v.fold_preparation.active());
            v.wall.prepared(v.source.pressure)
        };
        let scored = recruitment(0.0);
        assert!(scored > 0.0);
        assert_eq!(recruitment(0.5), scored);
        assert_eq!(recruitment(1.4), 0.0);
    }

    #[test]
    fn a_late_breath_knot_can_complete_the_plan_and_cancellation_clears_the_motor() {
        let mut v = HumanVoice::new(48000.0, BODY_FEMALE, 2);
        v.set_source(&SourcePatch {
            natural: Some(1.0), lungs: Some(1.0), lung_support: Some(0.85), tissue: Some(1.0),
            ..SourcePatch::NONE
        });
        let pitch = |hz| Targets::default().with(ControlKey::F0, hz);
        let air = |level| Targets::default().with(ControlKey::BREATH, level);
        v.schedule(&[
            Gesture::new(0.0, 1.4, 0.06, 0.06, 6.0, pitch(260.0)).label("pitch"),
            Gesture::new(0.0, 0.0, ENTRY_INTONATION.0, ENTRY_INTONATION.1, 6.0, pitch(255.0)).label("intonation"),
            Gesture::new(0.0, 1.4, 0.03, 0.03, 1.0, air(0.9)).label("breath"),
        ]);
        v.render(&mut [0.0; 1600]);
        assert!(v.fold_preparation.active());
        assert!(v.prepared_breath.is_some());
        v.schedule(&[Gesture::new(1.0, 1.1, 0.01, 0.01, 1.0, air(1.2)).label("breath")]);
        assert!(v.prepared_breath.is_some());
        let mut direct = v.clone();
        let late = Gesture::new(0.6, 0.8, 0.01, 0.01, 2.0, air(1.2)).label("breath");
        direct.score.add(late);
        v.schedule(&[late]);
        assert!(v.prepared_breath.is_none());
        let (mut a, mut b) = ([0.0; 1600], [0.0; 1600]);
        v.render(&mut a);
        direct.render(&mut b);
        assert!(a == b);
        assert!(v.prepared_breath.is_some());
        v.cancel_score();
        assert!(v.prepared_breath.is_none());
        assert!(!v.fold_preparation.active());
    }
}
