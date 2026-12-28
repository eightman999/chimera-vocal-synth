//! C-ABI bindings of the CHIMERA engine for the browser. No wasm-bindgen and no imports: the
//! AudioWorkletGlobalScope has no TextEncoder/TextDecoder or fetch, so everything crosses as
//! numbers and pointers into this module's linear memory.
//!
//! Ownership: every object is a handle (`*mut T` from `Box::into_raw`) freed by its `*_free`.
//! Buffers an object owns (output, gesture scratch, telemetry arrays) keep their address for the
//! object's lifetime; JavaScript must still re-create its typed-array views whenever
//! `memory.buffer` changes (memory growth detaches them), and copy telemetry before the next call.
//!
//! # Gesture records (layout version 11, [`GESTURE_RECORD`] = 296 bytes, little-endian)
//! | offset | type        | field |
//! |-------:|-------------|-------|
//! | 0      | f64         | t0 |
//! | 8      | f64         | t1 |
//! | 16     | f64         | rampIn |
//! | 24     | f64         | rampOut |
//! | 32     | f64         | strength |
//! | 40     | f64         | speed (NaN: absent) |
//! | 48     | f64         | releaseHold (NaN: absent) |
//! | 56     | f64         | tag (NaN: absent) |
//! | 64     | 24 × f64    | targets in ControlKey order: the 17 articulators (ArticKey order), then abduction, closure, breath, f0, vibrato, register, vibratoRate (NaN: absent) |
//! | 256    | u8          | label length in bytes (255: no label) |
//! | 257    | 24 × u8     | label, UTF-8, cut at a character boundary |
//! | 281    | 7 × u8      | padding |
//! | 288    | f64         | vibratoScale for live depth edits (NaN: absent) |
//!
//! (Version 1 was 272 bytes, without the register; versions 2 and 3 were 280, without vibratoRate.)
//!
//! # Beat-step records ([`STEP_RECORD`] = 48 bytes, in the same record area)
//! | offset | type     | field |
//! |-------:|----------|-------|
//! | 0      | u8       | id length in bytes (255: a rest) |
//! | 1      | 24 × u8  | sound id, UTF-8 |
//! | 25     | 7 × u8   | padding |
//! | 32     | f64      | note (MIDI; NaN: absent) |
//! | 40     | f64      | accent (NaN: absent) |

pub mod api;

use chimera::anatomy::human::{ArticPatch, BodyMix, BodyTraits, N_ARTIC};
use chimera::control::score::{Gesture, Label, N_CONTROL, Targets};
use chimera::engine::{Engine, MAX_SCHEDULE};
use chimera::phonetics::beatbox::{BeatStep, MAX_BEAT_STEPS};
use chimera::voice::human_voice::{SourcePatch, TELE_LABELS, VoiceTelemetry, VowelProfile};

use chimera::voice::stage::Stage;

pub const GESTURE_RECORD: usize = 296;
/// Where the label starts in a gesture record: after the targets.
const LABEL_AT: usize = 8 * (8 + N_CONTROL);
const VIBRATO_SCALE_AT: usize = GESTURE_RECORD - 8;
// One aligned f32 fits after the longest label, before vibratoScale.
const RING_BASE_AT: usize = VIBRATO_SCALE_AT - 4;
const _: () = assert!(LABEL_AT + 1 + Label::CAP <= RING_BASE_AT);
pub const STEP_RECORD: usize = 48;
/// The binary layouts the facade mirrors (gesture and step records, the source value area, the
/// telemetry block). 3: lungs and lungSupport in the source values, lungVolume in the telemetry.
/// 4: the vibratoRate key (288-byte gesture records), vibratoPulse in the source values.
/// 5: natural in the source values.
/// 6: vibratoScale after the label and padding (296-byte gesture records).
/// 7: cheeks, falsetto and growl in the source values.
/// 8: strain, raw and inhale in the source values, low and high in `engine_set_body`.
/// 9: thickness, tube, fossa and take in `engine_set_body`, onset and chest in the source values.
/// 10: tissue switch and four fold controls appended to the source values.
/// 11: foldAsymmetry at source index 29, four motion offsets after the means.
/// 12: abdomen at source index 30 and separate chest wall telemetry.
/// 13: larynxHeight and pharynxWidth at indices 31 and 32, with a 40-value scratch area.
/// 14: ringBase in the padding after the label. The stride stays at 296.
pub const LAYOUT_VERSION: u32 = 14;
/// Capacity of the shared source and articulation scratch area, in f64 values.
pub const VALUE_SLOTS: usize = 40;
/// Largest `engine_render` request (frames).
pub const MAX_RENDER: usize = 4096;

#[unsafe(no_mangle)]
pub extern "C" fn chimera_layout_version() -> u32 {
    LAYOUT_VERSION
}

#[unsafe(no_mangle)]
pub extern "C" fn chimera_gesture_record_size() -> u32 {
    GESTURE_RECORD as u32
}

// ------------------------------------------------------------------ memory for JS-owned buffers

/// Allocate `n` bytes (8-aligned) for JavaScript; free with `chimera_free(ptr, n)`.
#[unsafe(no_mangle)]
pub extern "C" fn chimera_alloc(n: usize) -> *mut u8 {
    let v: Vec<u64> = vec![0; n.div_ceil(8).max(1)];
    Box::into_raw(v.into_boxed_slice()) as *mut u8
}

/// # Safety
/// `p` and `n` must come from one `chimera_alloc` call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn chimera_free(p: *mut u8, n: usize) {
    if p.is_null() {
        return;
    }
    let words = n.div_ceil(8).max(1);
    drop(unsafe { Box::from_raw(core::ptr::slice_from_raw_parts_mut(p as *mut u64, words)) });
}

// ------------------------------------------------------------------ gesture records

fn opt(x: f64) -> Option<f64> {
    if x.is_nan() { None } else { Some(x) }
}

/// Decode one record (see the module docs).
pub fn read_gesture(b: &[u8]) -> Gesture {
    let f = |i: usize| f64::from_le_bytes(b[i * 8..i * 8 + 8].try_into().unwrap());
    let mut targets = Targets::default();
    for k in 0..N_CONTROL {
        targets.0[k] = f(8 + k);
    }
    let len = b[LABEL_AT];
    let label = if len == 255 { None } else { Some(Label::from_bytes(&b[LABEL_AT + 1..LABEL_AT + 1 + (len as usize).min(Label::CAP)])) };
    let vibrato_scale = opt(f(VIBRATO_SCALE_AT / 8));
    let ring_base = f32::from_le_bytes(b[RING_BASE_AT..VIBRATO_SCALE_AT].try_into().unwrap());
    Gesture { t0: f(0), t1: f(1), ramp_in: f(2), ramp_out: f(3), strength: f(4), speed: opt(f(5)), release_hold: opt(f(6)), tag: opt(f(7)), targets, label, vibrato_scale, ring_base }
}

/// Encode one record (the inverse of [`read_gesture`]).
pub fn write_gesture(g: &Gesture, b: &mut [u8]) {
    let mut put = |i: usize, x: f64| b[i * 8..i * 8 + 8].copy_from_slice(&x.to_le_bytes());
    for (i, x) in [g.t0, g.t1, g.ramp_in, g.ramp_out, g.strength, g.speed.unwrap_or(f64::NAN), g.release_hold.unwrap_or(f64::NAN), g.tag.unwrap_or(f64::NAN)].into_iter().enumerate() {
        put(i, x);
    }
    for k in 0..N_CONTROL {
        put(8 + k, g.targets.0[k]);
    }
    put(VIBRATO_SCALE_AT / 8, g.vibrato_scale.unwrap_or(f64::NAN));
    b[RING_BASE_AT..VIBRATO_SCALE_AT].copy_from_slice(&g.ring_base.to_le_bytes());
    match &g.label {
        None => b[LABEL_AT] = 255,
        Some(l) => {
            let bytes = l.as_bytes();
            b[LABEL_AT] = bytes.len() as u8;
            b[LABEL_AT + 1..LABEL_AT + 1 + bytes.len()].copy_from_slice(bytes);
        }
    }
}

// ------------------------------------------------------------------ the engine (audio thread)

/// An engine and the buffers JavaScript reads and writes.
pub struct Handle {
    engine: Engine,
    out: Vec<f32>,
    right: Vec<f32>,
    /// MAX_SCHEDULE gesture records written by JS before `engine_schedule`
    records: Vec<u8>,
    /// N_ARTIC values (NaN: absent) for `engine_set_artic`; also source values for `engine_set_source`
    values: Vec<f64>,
    tele: VoiceTelemetry,
    /// the flat telemetry block (see `engine_telemetry`)
    tele_block: Vec<f64>,
    /// active gesture labels: up to 4 × (length byte + 24 bytes)
    tele_labels: Vec<u8>,
    /// Optional offline microscope. Never written on the audio path.
    motion: [f64; 12],
    breath: [f64; 4],
    stage_motion: [f64; 8],
    /// the creature's telemetry (sized when it is chosen) and its flat block
    ctele: Option<chimera::creatures::voice::CreatureTelemetry>,
    ctele_block: Vec<f64>,
}

#[unsafe(no_mangle)]
pub extern "C" fn engine_new(sample_rate: f64) -> *mut Handle {
    let mut h = Box::new(Handle {
        engine: Engine::new(sample_rate),
        out: vec![0.0; MAX_RENDER],
        right: vec![0.0; MAX_RENDER],
        records: vec![0u8; MAX_SCHEDULE * GESTURE_RECORD],
        values: vec![f64::NAN; VALUE_SLOTS],
        tele: VoiceTelemetry::default(),
        tele_block: Vec::with_capacity(TELE_HEADER + 1024),
        tele_labels: vec![0u8; TELE_LABELS],
        motion: [0.0; 12],
        breath: [0.0; 4],
        stage_motion: [0.0; 8],
        ctele: None,
        ctele_block: Vec::new(),
    });
    // size every telemetry buffer once, so later snapshots reuse them
    h.engine.telemetry(&mut h.tele);
    Box::into_raw(h)
}

/// # Safety
/// `h` must come from `engine_new` and not be used afterwards.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn engine_free(h: *mut Handle) {
    if !h.is_null() {
        drop(unsafe { Box::from_raw(h) });
    }
}

macro_rules! handle {
    ($h:expr) => {
        unsafe { &mut *$h }
    };
}

/// Render `n` (≤ MAX_RENDER) frames; returns the output buffer's address.
///
/// # Safety
/// `h` must be a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn engine_render(h: *mut Handle, n: usize) -> *const f32 {
    let h = handle!(h);
    let n = n.min(MAX_RENDER);
    h.engine.render(&mut h.out[..n]);
    h.out.as_ptr()
}

/// Render up to MAX_RENDER frames. Return the left channel, paired with `engine_right`.
///
/// # Safety
/// `h` must be a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn engine_render_stereo(h: *mut Handle, n: usize) -> *const f32 {
    let h = handle!(h);
    let n = n.min(MAX_RENDER);
    h.engine.render_stereo(&mut h.out[..n], &mut h.right[..n]);
    h.out.as_ptr()
}

/// Right channel of the last `engine_render_stereo`. Does not advance the voice.
///
/// # Safety
/// `h` must be a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn engine_right(h: *mut Handle) -> *const f32 {
    handle!(h).right.as_ptr()
}

/// The record area JavaScript fills before `engine_schedule` (MAX_SCHEDULE records).
///
/// # Safety
/// `h` must be a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn engine_records(h: *mut Handle) -> *mut u8 {
    handle!(h).records.as_mut_ptr()
}

/// Schedule `count` records from the record area, times relative to now + `lead`. Returns the
/// offset added (the plan's time 0 on the voice clock).
///
/// # Safety
/// `h` must be a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn engine_schedule(h: *mut Handle, count: usize, lead: f64, replace: u32) -> f64 {
    let h = handle!(h);
    let count = count.min(MAX_SCHEDULE);
    let records = h.records[..count * GESTURE_RECORD].chunks_exact(GESTURE_RECORD);
    h.engine.schedule_iter(records.map(read_gesture), lead, replace != 0)
}

/// Gestures the score has room for. JavaScript sends a long plan in pieces and stops here: past
/// it they'd be encoded only to be dropped.
///
/// # Safety
/// `h` must be a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn engine_score_room(h: *mut Handle) -> usize {
    handle!(h).engine.score().room()
}

/// Count `n` gestures of a plan as dropped: past the score's room, they weren't sent.
///
/// # Safety
/// `h` must be a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn engine_refuse(h: *mut Handle, n: usize) {
    handle!(h).engine.refuse(n);
}

/// A scratch array of [`VALUE_SLOTS`] f64 for value-carrying calls (artic patches, source patches).
///
/// # Safety
/// `h` must be a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn engine_values(h: *mut Handle) -> *mut f64 {
    handle!(h).values.as_mut_ptr()
}

/// Apply the articulation in the value area (N_ARTIC values in ArticKey order, NaN: unchanged).
/// `tip_free`: 0 false, 1 true, anything else unchanged.
///
/// # Safety
/// `h` must be a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn engine_set_artic(h: *mut Handle, tip_free: u32) {
    let h = handle!(h);
    let mut p = ArticPatch::default();
    for k in 0..N_ARTIC {
        p.values[k] = opt(h.values[k]);
    }
    let tf = match tip_free {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    };
    h.engine.set_artic(&p, tf);
}

/// Interior airway time steps run with pressure-driven folds, modulo 2^32.
/// Useful to verify the source actually used by an offline performance.
///
/// # Safety
/// `h` must be a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn engine_tissue_steps(h: *mut Handle) -> u32 {
    handle!(h).engine.voice().glottis.tissue_state().steps
}

/// Completed oscillations observed at the inferior edge, modulo 2^32.
///
/// # Safety
/// `h` must be a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn engine_tissue_cycles(h: *mut Handle) -> u32 {
    handle!(h).engine.voice().glottis.tissue_state().cycles
}

/// Opening of the moving ventricular slit (cm², including the residual
/// gap). Zero when the pair is inactive, including the pulse source.
///
/// # Safety
/// `h` must be a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn engine_ventricular_area(h: *mut Handle) -> f64 {
    handle!(h).engine.voice().glottis.ventricular_area().unwrap_or(0.0)
}

/// Last mechanical state in reference coordinates, or zeros for the pulse
/// source. Six pairs of doubles, inferior then superior. Mean displacement
/// (cm), mid-length half-gap (cm), mean velocity (cm/s), air load per fold
/// (dyn), and left minus right over two for displacement and velocity.
/// No effect on rendering or the regular two-cycle telemetry buffer.
///
/// # Safety
/// `h` must be a live handle. Copy the result before another call or free.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn engine_tissue_motion(h: *mut Handle) -> *const f64 {
    let h = handle!(h);
    let s = h.engine.voice().glottis.tissue_state();
    h.motion = [
        s.lower, s.upper, s.lower_gap, s.upper_gap,
        s.lower_velocity, s.upper_velocity, s.drive, s.upper_drive,
        s.lower_offset, s.upper_offset, s.lower_velocity_offset, s.upper_velocity_offset,
    ];
    h.motion.as_ptr()
}

/// Current lateral width of the lower pharynx as a ratio to neutral.
///
/// # Safety
/// `h` must be a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn engine_pharynx_width(h: *mut Handle) -> f64 {
    handle!(h).engine.voice().airway.pharynx_width()
}

/// Signed rib cage and abdomen excursions (fractions of vital capacity),
/// inspiratory check and pre-mix pressure correction (cm H₂O). Zero when off.
///
/// # Safety
/// `h` must be a live handle. Copy the result before another call or free.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn engine_breath_motion(h: *mut Handle) -> *const f64 {
    let h = handle!(h);
    h.breath = h.engine.voice().breath_motion();
    h.breath.as_ptr()
}

/// Whole-body motion. First five in metres, larynx in cm, pressure in cm H₂O and hallux force in N.
///
/// # Safety
/// `h` must be a live handle. Copy before another call or free.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn engine_stage_motion(h: *mut Handle) -> *const f64 {
    let h = handle!(h);
    h.stage_motion = h.engine.voice().stage_motion();
    h.stage_motion.as_ptr()
}

/// Replace the selected reference masses without changing the gesture layout.
/// For each edited part the record scratch holds 11 little-endian f64 values
/// in HumanVoice::set_body_masses order. Empty restores the original body.
/// No allocation, no score reset. A bad row leaves the previous body intact.
///
/// # Safety
/// `h` must be a live handle with `count` complete rows already written.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn engine_set_body_masses(h: *mut Handle, count: usize) -> u32 {
    const STRIDE: usize = 11 * 8;
    let h = handle!(h);
    if count > MAX_SCHEDULE {
        return 0;
    }
    let rows = h.records[..count * STRIDE].chunks_exact(STRIDE).map(|row| {
        core::array::from_fn(|i| f64::from_le_bytes(row[8 * i..8 * (i + 1)].try_into().unwrap()))
    });
    u32::from(h.engine.voice_mut().set_body_masses(rows).is_ok())
}

/// Change the pressure response of sung /a/ without replacing a voice or score.
///
/// # Safety
/// `h` must be a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn engine_set_vowel_dynamics(h: *mut Handle, amount: f64, profile: usize) {
    let profile = VowelProfile::ALL.get(profile).copied().unwrap_or_default();
    handle!(h).engine.voice_mut().set_vowel_dynamics(amount, profile);
}

/// Complete independent performance controls in STAGE_KEYS order (stage.ts).
/// Shares scratch space, not the source, gesture or telemetry layouts.
///
/// # Safety
/// `h` must be a live handle. Write all 16 values before calling this.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn engine_set_stage(h: *mut Handle) {
    let h = handle!(h);
    let v = &h.values;
    h.engine.set_stage(Stage {
        motion: v[0], lean: v[1], neck: v[2], pelvis: v[3], knees: v[4],
        arms: v[5], toes: v[6], brace: v[7], recline: v[8],
        mass: v[9], atlas: v[10],
        mic: v[11] == 1.0, mic_x: v[12], mic_y: v[13], mic_z: v[14], mic_width: v[15],
    });
}

/// Source values in the value area, in this order (NaN: unchanged): f0, glide, pressure,
/// breathiness, tension, fry, roughness, vibratoDepth, vibratoRate, drift, voiced (0/1), brightness,
/// lungs, lungSupport, vibratoPulse, natural, cheeks, falsetto, growl, strain, raw, inhale, onset, chest, tissue (0/1),
/// upperMass, foldCoupling, foldDamping, restGap (all relative to 1), foldAsymmetry (0..0.12), abdomen (0.14..0.55),
/// larynxHeight (−0.8..0.8 cm), pharynxWidth (0.75..1.30).
///
/// # Safety
/// `h` must be a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn engine_set_source(h: *mut Handle) {
    let h = handle!(h);
    let v = &h.values;
    let p = SourcePatch {
        f0: opt(v[0]),
        glide: opt(v[1]),
        pressure: opt(v[2]),
        breathiness: opt(v[3]),
        tension: opt(v[4]),
        fry: opt(v[5]),
        roughness: opt(v[6]),
        vibrato_depth: opt(v[7]),
        vibrato_rate: opt(v[8]),
        drift: opt(v[9]),
        voiced: opt(v[10]).map(|x| x != 0.0),
        brightness: opt(v[11]),
        lungs: opt(v[12]),
        lung_support: opt(v[13]),
        vibrato_pulse: opt(v[14]),
        softness: None,
        natural: opt(v[15]),
        cheeks: opt(v[16]),
        falsetto: opt(v[17]),
        growl: opt(v[18]),
        strain: opt(v[19]),
        raw: opt(v[20]),
        inhale: opt(v[21]),
        onset: opt(v[22]),
        chest: opt(v[23]),
        tissue: opt(v[24]),
        upper_mass: opt(v[25]),
        fold_coupling: opt(v[26]),
        fold_damping: opt(v[27]),
        rest_gap: opt(v[28]),
        fold_asymmetry: opt(v[29]),
        abdomen: opt(v[30]),
        larynx_height: opt(v[31]),
        pharynx_width: opt(v[32]),
    };
    h.engine.set_source(&p);
}

/// # Safety
/// `h` must be a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn engine_set_gate(h: *mut Handle, level: f64) {
    handle!(h).engine.set_gate(level);
}

/// Switch body: `female` 0 (male) … 1 (female), `child` 0 (adult) … 1 (child); see `BodyMix`. Then
/// the build, `BodyTraits` (NaN, which is also what JavaScript passes for a missing argument: average).
/// Allocates. The new voice's node counts can be read with `engine_n_ph`/`engine_n_or`.
///
/// # Safety
/// `h` must be a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn engine_set_body(h: *mut Handle, female: f64, child: f64, size: f64, throat: f64, folds: f64, sinuses: f64, low: f64, high: f64, thickness: f64, tube: f64, fossa: f64, take: f64) {
    let h = handle!(h);
    h.engine.set_body(BodyMix::new(female, child).with_traits(BodyTraits { size, throat, folds, sinuses, low, high, thickness, tube, fossa, take }));
    h.engine.telemetry(&mut h.tele); // resize the telemetry buffers for the new voice
}

/// # Safety
/// `h` must be a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn engine_stop_speech(h: *mut Handle) {
    handle!(h).engine.stop_speech();
}

/// # Safety
/// `h` must be a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn engine_release(h: *mut Handle, tag: f64) {
    handle!(h).engine.release(tag);
}

/// # Safety
/// `h` must be a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn engine_set_sung_vibrato(h: *mut Handle, cents: f64) {
    handle!(h).engine.set_sung_vibrato(cents);
}

/// # Safety
/// `h` must be a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn engine_clock(h: *mut Handle) -> f64 {
    handle!(h).engine.clock()
}

/// # Safety
/// `h` must be a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn engine_n_ph(h: *mut Handle) -> u32 {
    handle!(h).engine.info().n_ph as u32
}

/// # Safety
/// `h` must be a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn engine_n_or(h: *mut Handle) -> u32 {
    handle!(h).engine.info().n_or as u32
}

/// # Safety
/// `h` must be a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn engine_body_female(h: *mut Handle) -> f64 {
    handle!(h).engine.info().body.female
}

/// # Safety
/// `h` must be a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn engine_body_child(h: *mut Handle) -> f64 {
    handle!(h).engine.info().body.child
}

/// Evaluate one of the engine's math functions (diagnostics: native and wasm must agree bit for
/// bit). 0 sin 1 cos 2 tan 3 exp 4 ln 5 log10 6 log2 7 pow 8 tanh 9 atan2 10 acos 11 cbrt 12 hypot 13 sqrt.
#[unsafe(no_mangle)]
pub extern "C" fn chimera_probe(f: u32, x: f64, y: f64) -> f64 {
    use chimera::math as m;
    match f {
        0 => m::sin(x),
        1 => m::cos(x),
        2 => m::tan(x),
        3 => m::exp(x),
        4 => m::ln(x),
        5 => m::log10(x),
        6 => m::log2(x),
        7 => m::pow(x, y),
        8 => m::tanh(x),
        9 => m::atan2(x, y),
        10 => m::acos(x),
        11 => m::cbrt(x),
        12 => m::hypot(x, y),
        13 => m::sqrt(x),
        _ => f64::NAN,
    }
}

pub use chimera::voice::human_voice::TELE_HEADER;

/// Take a human-voice telemetry snapshot (resets its interval measurements: RMS levels) into the
/// flat f64 block whose address it returns; active gesture labels go to `engine_tele_labels`.
///
/// # Safety
/// `h` must be a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn engine_telemetry(h: *mut Handle) -> *const f64 {
    let h = handle!(h);
    h.engine.telemetry(&mut h.tele);
    h.tele.write_flat(&mut h.tele_block, &mut h.tele_labels);
    h.tele_block.as_ptr()
}

/// The active-label area of the last telemetry snapshot: up to 4 × (length byte, 24 bytes).
///
/// # Safety
/// `h` must be a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn engine_tele_labels(h: *mut Handle) -> *const u8 {
    handle!(h).tele_labels.as_ptr()
}

/// Decode a beat-step record (see the module docs).
pub fn read_step(b: &[u8]) -> Option<BeatStep> {
    let len = b[0];
    if len == 255 {
        return None;
    }
    let f = |o: usize| f64::from_le_bytes(b[o..o + 8].try_into().unwrap());
    Some(BeatStep { id: Label::from_bytes(&b[1..1 + (len as usize).min(Label::CAP)]), note: opt(f(32)), accent: opt(f(40)) })
}

/// The sequencer. `count` step records in the record area replace the pattern if `has_steps`;
/// `bpm`/`swing` NaN keep the current value; `playing` 0 stop, 1 start, other: unchanged.
///
/// # Safety
/// `h` must be a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn engine_set_beat(h: *mut Handle, has_steps: u32, count: usize, bpm: f64, swing: f64, playing: u32) {
    let h = handle!(h);
    if has_steps != 0 {
        let count = count.min(MAX_BEAT_STEPS);
        let mut steps = [None; MAX_BEAT_STEPS];
        for (i, s) in steps.iter_mut().enumerate().take(count) {
            *s = read_step(&h.records[i * STEP_RECORD..(i + 1) * STEP_RECORD]);
        }
        h.engine.set_beat_steps(&steps[..count]);
    }
    if !bpm.is_nan() || !swing.is_nan() {
        h.engine.set_beat_tempo(opt(bpm), opt(swing));
    }
    match playing {
        0 => h.engine.set_beat_playing(false),
        1 => h.engine.set_beat_playing(true),
        _ => {}
    }
}

/// Play the sound of the first step record of the record area as soon as the mouth can.
///
/// # Safety
/// `h` must be a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn engine_beat_hit(h: *mut Handle) {
    let h = handle!(h);
    if let Some(step) = read_step(&h.records[..STEP_RECORD]) {
        h.engine.beat_hit(&step);
    }
}

/// The beat step under the playhead (−1: stopped).
///
/// # Safety
/// `h` must be a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn engine_beat_step(h: *mut Handle) -> f64 {
    handle!(h).engine.beat_step() as f64
}

// ------------------------------------------------------------------ creatures

/// Switch to a creature: `{"id": …, "params": {name: value}}` as UTF-8 JSON at `ptr..ptr+len`.
/// Allocates (not real-time). The result buffer (`chimera_result_ptr`) receives what the worklet
/// needs to address it by index: `{id, params: [key], calls: [id], tubes: [{name, n}], sources: [key]}`.
/// Returns 0, or 1 with `{error}` (unknown creature: the human voice keeps playing).
///
/// # Safety
/// `h` must be a live handle; `ptr..ptr+len` readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn engine_set_creature(h: *mut Handle, ptr: *const u8, len: usize) -> u32 {
    let h = handle!(h);
    let bytes = unsafe { core::slice::from_raw_parts(ptr, len) };
    let req: serde_json::Value = match serde_json::from_slice(bytes) {
        Ok(v) => v,
        Err(e) => return api::set_result(Err(format!("bad request: {e}"))),
    };
    let id = req.get("id").and_then(|v| v.as_str()).unwrap_or("");
    let Some(def) = chimera::creatures::creature_by_id(id) else {
        return api::set_result(Err(format!("no creature {id}")));
    };
    let mut initial = Vec::new();
    if let Some(m) = req.get("params").and_then(|v| v.as_object()) {
        for (k, v) in m {
            if let (Some(i), Some(x)) = (def.param_index(k), v.as_f64()) {
                initial.push((i, x));
            }
        }
    }
    h.engine.set_creature(Some(def), &initial);
    // a filled snapshot (taken now, while switching allocates anyway) gives the layout the
    // worklet decodes and the block's capacity; `new_telemetry` alone only reserves room
    let mut t = h.engine.creature().unwrap().new_telemetry();
    h.engine.creature_telemetry(&mut t);
    let info = serde_json::json!({
        "id": def.id,
        "params": def.params.iter().map(|p| p.key).collect::<Vec<_>>(),
        "calls": def.calls.iter().map(|c| c.id).collect::<Vec<_>>(),
        "tubes": t.tubes.iter().map(|tb| serde_json::json!({ "name": tb.name, "n": tb.areas.len() })).collect::<Vec<_>>(),
        "sources": t.source.iter().map(|(k, _)| *k).collect::<Vec<_>>(),
    });
    let n = 4 + t.params.len() + t.tubes.iter().map(|tb| 2 * tb.areas.len()).sum::<usize>() + t.source.len();
    h.ctele_block = Vec::with_capacity(n);
    h.ctele = Some(t);
    api::set_result(Ok(info))
}

/// Back to the human voice (its clock resumes where it stopped).
///
/// # Safety
/// `h` must be a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn engine_set_human(h: *mut Handle) {
    let h = handle!(h);
    h.engine.set_creature(None, &[]);
    h.ctele = None;
}

/// Set one of the creature's params (its index in the def).
///
/// # Safety
/// `h` must be a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn engine_creature_param(h: *mut Handle, index: usize, value: f64) {
    handle!(h).engine.set_creature_params(&[(index, value)]);
}

/// Play the creature's call `index`; `pitch`/`amp` NaN: the call's own.
///
/// # Safety
/// `h` must be a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn engine_play_call(h: *mut Handle, index: usize, pitch: f64, amp: f64) {
    handle!(h).engine.play_call(index, opt(pitch), opt(amp));
}

/// # Safety
/// `h` must be a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn engine_stop_call(h: *mut Handle) {
    handle!(h).engine.stop_call();
}

/// Take the creature's telemetry (resets its RMS measurements) into a flat f64 block: gate,
/// outRms, clock, the active call's index (−1: none), the params in def order, then per tube (in
/// the switch's `tubes` order) its areas then its RMS, then the source values. Null when the human
/// voice is playing.
///
/// # Safety
/// `h` must be a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn engine_creature_telemetry(h: *mut Handle) -> *const f64 {
    let h = handle!(h);
    let Some(t) = h.ctele.as_mut() else { return core::ptr::null() };
    if !h.engine.creature_telemetry(t) {
        return core::ptr::null();
    }
    let b = &mut h.ctele_block;
    b.clear();
    let call = match (t.call, h.engine.creature()) {
        (Some(id), Some(c)) => c.def.call_index(id).map_or(-1.0, |i| i as f64),
        _ => -1.0,
    };
    b.extend_from_slice(&[t.gate, t.out_rms, t.clock, call]);
    b.extend(t.params.iter().map(|(_, v)| *v));
    for tb in &t.tubes {
        b.extend(tb.areas.iter().map(|x| *x as f64));
        b.extend(tb.rms.iter().map(|x| *x as f64));
    }
    b.extend(t.source.iter().map(|(_, v)| *v));
    b.as_ptr()
}

/// The human voice's gesture score as JSON in the result buffer (diagnostics and tests; allocates).
///
/// # Safety
/// `h` must be a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn engine_score_json(h: *mut Handle) -> u32 {
    let h = handle!(h);
    api::set_result(serde_json::to_value(h.engine.score().gestures()).map_err(|e| e.to_string()))
}

#[test]
fn lower_tract_slots_match_named_source_patches() {
    let h = engine_new(48000.0);
    // A fresh buffer contains only NaNs. Each subsequent call sends a
    // partial change, like the worklet when only one dial is being moved.
    unsafe {
        let mut expected = (*h).engine.voice().source;
        assert_eq!((expected.larynx_height, expected.pharynx_width), (0.0, 1.0));
        for (slot, key, value) in [(30, "abdomen", 0.14), (31, "larynxHeight", -0.4), (32, "pharynxWidth", 1.25)] {
            let patch: SourcePatch = serde_json::from_value(serde_json::json!({(key): value})).unwrap();
            patch.apply(&mut expected);
            let values = std::slice::from_raw_parts_mut(engine_values(h), VALUE_SLOTS);
            values.fill(f64::NAN);
            values[slot] = value;
            engine_set_source(h);
            assert_eq!((*h).engine.voice().source, expected, "{key}");
        }
        engine_free(h);
    }
}
