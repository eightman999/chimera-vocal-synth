//! Singing: syllables on notes, through the same gestural planner as speech.
//!  - A note's vowel lands on the beat. Its onset consonants are sung just before it (they take
//!    their time from the previous note, as singers do), its coda just before the next onset.
//!  - Diphthongs sustain their first vowel and glide to the second at the end of the note. A rising
//!    one's medial glide is sung with the onset, so the main vowel holds from the beat.
//!  - A closing rhyme (`Syllable::closing`, Mandarin's) ends in one movement: its off-glide or its
//!    nasal coda is where the vowel ends up at the end of the note, not a part held after it.
//!  - A melisma ("-") carries the vowel onto further notes; the coda waits for the last of them.
//!  - Vibrato blooms a quarter of a second into a held vowel.
//!
//! Live playing uses open-ended notes: a key press sings the onset and starts a vowel that lasts
//! until the key is released (tagged gestures, ended with GestureScore.release), and the release
//! sings the glide and the coda.
//!
//! [`plan_song`] allocates and runs off the audio thread. The live planners come in two forms:
//! `*_into` over a [`LiveSyllable`] allocates nothing once its `Vec` has capacity (the plugin's
//! audio thread); the plain ones over a [`Syllable`] return a `Vec` (the browser's JSON API).

use super::inventory::{HELD_JAW, Manner, Voicing, phoneme};
use crate::anatomy::human::{ArticKey, BodyMix, NEUTRAL, tongue_body_in_head, tongue_body_in_jaw};
use super::planner::{BREATH_RAMP_IN, EXHALE_LABEL, SUNG_BREATH_TAIL, PitchAdapt, PlanOptions, SungPosture, TimedSegment, held_vowel, offglide, onglide, plan_timed, plan_utterance, sung_vowel_artic};
use super::{Bend, Edge, Intonation, Plan, PlannedSegment, Segment, Syllable};
use crate::control::score::{ControlKey, Gesture, Label, Targets};
use crate::math::{PI, clamp, cos, js_max, js_min, smoothstep};
use crate::voice::human_voice::{LUNG_DEEP_AT, LUNG_FULL, LUNG_INHALE, LUNG_INHALE_DEEP, LUNG_REACTION, LUNG_VC};
use serde::{Deserialize, Serialize};
use smallvec::SmallVec;

/// `440 · 2^((m − 69)/12)`, the same formula and operation order as `sing.ts`.
pub use crate::math::midi_to_hz;

/// sung consonants are a little shorter than spoken ones
fn cdur(ipa: &str, body: BodyMix, k: f64) -> f64 {
    phoneme(ipa, body).map_or(0.07, |d| d.dur) * k
}

/// Sung consonants: a duration the front end gives is its own (a language's timing: Mandarin's long
/// nasal codas); otherwise the phoneme's spoken length times `k`. Either is squeezed when a note is
/// too short for it.
fn consonants(segs: &[Segment], body: BodyMix, k: f64) -> Vec<Segment> {
    segs.iter().map(|c| Segment { ipa: c.ipa.clone(), dur: Some(c.dur.unwrap_or_else(|| cdur(&c.ipa, body, k))), aspirated: c.aspirated, vot: c.vot, short_ramp: c.short_ramp, abduction_scale: c.abduction_scale, palatalized: c.palatalized, breathy: c.breathy, lateral_release: c.lateral_release, ..Default::default() }).collect()
}

/// A sung vowel (or one half of a diphthong) at the note's pitch, with the sound marks of the
/// syllable's nucleus.
fn nucleus_part(ipa: &str, dur: f64, hz: f64, nucleus: &Segment) -> Segment {
    Segment { ipa: ipa.to_string(), dur: Some(dur), f0: Some(hz), stress: Some(1), nasalized: nucleus.nasalized, breathy: nucleus.breathy, ..Default::default() }
}

/// Sung consonants at their note's pitch: an onset consonant moves the pitch to the new note
/// before its vowel (as singers do), a coda holds the old one.
fn consonants_at(segs: &[Segment], body: BodyMix, k: f64, hz: f64) -> Vec<Segment> {
    let mut out = consonants(segs, body, k);
    for c in out.iter_mut() {
        c.f0 = Some(hz);
    }
    out
}

/// A falling diphthong (or a triphthong) glides off over this share of its held part, unless its
/// syllable's rhyme is closing (Syllable::closing).
const OFFGLIDE: f64 = 0.2;

/// A rising nucleus's medial glide is sung as the last part of the note's onset, this long (s): a
/// quick transition that ends on the beat, co-produced with the initial consonant (the lips round
/// or the tongue fronts while the consonant is made), and the main vowel carries the beat. Sung on
/// the beat as a vowel of its own (up to 120 ms, a quarter of the vowel) it was a plateau: the jaw
/// and tongue sat at the glide's posture for 80-100 ms and the main vowel was 90% reached 200 ms
/// after the beat, and listening diagnoses of the renders heard 两 as li-ang, 快 as ku-ai (language
/// models, asked after a native speaker called the singing a foreigner's). As an onset consonant
/// before the consonants (the design before that) the glide was lost to the recogniser (话 hua
/// toward 哈 ha); it follows the initial, so it keeps its own time, and is a vowel segment, so it
/// takes the Öhman coarticulation of a vowel rather than a consonant's constriction.
const MEDIAL_GLIDE: f64 = 0.05;

/// A closing rhyme (`Syllable::closing`, Mandarin's) ends in one movement, over at most this share
/// of the vowel: on a short note the main vowel keeps the rest, on a long one the movement is as
/// long as the front end says and the vowel holds until then. Before, the ending was a part of its
/// own: 奥 ao sung for 1.3 s was [a] still for 0.76 s, a jump in 80 ms, then [ʊ] still for 0.35 s,
/// and 昂 ang was an oral [ɑ], a 40 ms jump of the tongue body, then 0.4 s of murmur: a native
/// listener heard two sounds (a-u, an-ng) where Mandarin has one.
const CLOSING_SHARE: f64 = 0.6;
/// In a closing rhyme the tongue body is this far on its way to a velar coda when the coda closes
/// (its strength against the vowel's 1.0: 1.2 is 55 % of the way), over this long at most (s). The
/// dorsum is slow, so -ng is heard in the vowel's last 150 ms before the closure.
const CLOSING_VELAR: f64 = 1.2;
const CLOSING_APPROACH_MAX: f64 = 0.15;
/// And toward an alveolar coda the tongue body fronts and rises (the body posture of an alveolar
/// closure, as `oral_gestures` holds it during one), 0.6: 37 % of the way. This is what tells -n
/// from -ng before the closure: 安 an's vowel ends fronted ([aɛ̃n], F2 rising), 昂 ang's backed.
const CLOSING_ALVEOLAR: f64 = 0.6;

/// a sung vowel keeps at least this long when a short note squeezes its consonants (s)
const MIN_VOWEL: f64 = 0.05;
/// a squeezed consonant keeps at least this long (s); a flap is 16 ms
const MIN_CONSONANT: f64 = 0.012;
/// A phrase's first movement begins this long before its first segment (s): the planner lays
/// segments out 60 ms after the plan's start, and a stop's closing begins 1 ms before that.
const PHRASE_LEAD: f64 = 0.062;

/// Fit the consonants between a vowel and the next one into `span`, the time from the vowel's
/// beat to the next vowel's (or to the end of a phrase's last note): when they leave the vowel
/// less than [`MIN_VOWEL`], they shrink in proportion (each down to [`MIN_CONSONANT`]), so the
/// next vowel still lands on its beat and a fast run doesn't drift later note by note.
fn fit(groups: [&mut [Segment]; 2], span: f64) {
    let [a, b] = groups;
    let cons = total(a) + total(b);
    let room = span - MIN_VOWEL;
    if cons <= room || cons <= 0.0 {
        return;
    }
    let scale = js_max(0.0, room) / cons;
    for c in a.iter_mut().chain(b.iter_mut()) {
        c.dur = Some(js_max(MIN_CONSONANT, c.dur.unwrap_or(0.0) * scale));
    }
}

fn total(segs: &[Segment]) -> f64 {
    segs.iter().fold(0.0, |s, c| s + c.dur.unwrap_or(0.0))
}

fn vibrato_gesture(t0: f64, t1: f64, depth: f64, tag: Option<f64>) -> Gesture {
    let mut g = Gesture::new(t0 + 0.22, t1, 0.3, 0.06, 4.0, Targets::default().with(ControlKey::VIBRATO, depth)).label("vibrato");
    g.tag = tag;
    g
}

/// A held vowel's vibrato in a song, from a to b, held back by `late` 0..1
/// ([`SongOptions::vibrato_late`]): kayōkyoku holds a long note straight and adds the wave late.
/// At 0 it is [`vibrato_gesture`] (fully there 0.22 s in, its 0.3 s ramp before that). Otherwise
/// the wave starts at max(a + 0.22, a + [`VIBRATO_LATE_SHARE`]·late·(b − a)) and blooms after
/// that over at most 0.3 s and at most half of what is left.
fn sung_vibrato(a: f64, b: f64, depth: f64, late: f64) -> Gesture {
    if late <= 0.0 {
        return vibrato_gesture(a, b, depth, None);
    }
    let start = js_max(a + 0.22, a + VIBRATO_LATE_SHARE * late * (b - a));
    let ramp = js_min(0.3, 0.5 * (b - start));
    Gesture::new(start + ramp, b, ramp, 0.06, 4.0, Targets::default().with(ControlKey::VIBRATO, depth)).label("vibrato")
}

/// What shapes one held vowel's vibrato beyond [`sung_vibrato`]: the style's course
/// ([`shaped_vibrato_style`]), the note's variety (factors on the onset delay and the depth), and
/// the ornaments' room: `cut`, where a kobushi turn or a fall's drop begins (the vibrato has faded
/// out by then), and `not_before`, where a shakuri's slide has arrived (its bloom starts no earlier).
#[derive(Clone, Copy, Debug)]
struct VibratoCourse {
    style: VibratoStyle,
    delay: f64,
    depth: f64,
    cut: Option<f64>,
    not_before: f64,
}

/// Two values in −1..1 from a note's index and pitch, for its vibrato's onset delay and depth: low-
/// discrepancy sequences over the index (the golden ratio's and the plastic number's fractions),
/// shifted by the pitch, so consecutive notes always differ (the planner keeps no random state).
fn note_variety(k: usize, midi: f64) -> (f64, f64) {
    let frac = |x: f64| x - x.floor();
    let k = k as f64;
    (2.0 * frac(0.618_034 * k + 0.130_9 * midi) - 1.0, 2.0 * frac(0.754_878 * k + 0.569_8 * midi + 0.5) - 1.0)
}

/// A held vowel's vibrato from a to b (s) at `depth` cents, held back by `late` as [`sung_vibrato`],
/// shaped by `c`. With nothing to shape it is exactly [`sung_vibrato`].
fn push_sung_vibrato(a: f64, b: f64, depth: f64, late: f64, c: &VibratoCourse, out: &mut Vec<Gesture>) {
    // where today's bloom starts and how long it takes
    let (lead, share) = (0.22 * c.delay, VIBRATO_LATE_SHARE * late * c.delay);
    let (mut start, mut ramp) = if late <= 0.0 {
        (a + lead - 0.3, 0.3)
    } else {
        let s = js_max(a + lead, a + share * (b - a));
        (s, js_min(0.3, 0.5 * (b - s)))
    };
    let plain = c.style == VibratoStyle::PLAIN && c.delay == 1.0 && c.depth == 1.0 && c.cut.is_none() && c.not_before <= start;
    if plain {
        out.push(sung_vibrato(a, b, depth, late));
        return;
    }
    start = js_max(start, c.not_before);
    // the wave holds until `end`, then ends with the vowel (as today) or fades out before the ornament
    let end = c.cut.map_or(b, |t| t - VIBRATO_FADE);
    if end - start < VIBRATO_MIN_COURSE {
        return;
    }
    ramp = js_min(ramp, 0.5 * (end - start));
    let full = start + ramp;
    let rout = if c.cut.is_some() { VIBRATO_FADE } else { 0.06 };
    let d = depth * c.style.depth * c.depth;
    let vib = |t0, t1, rise, fall, amount| {
        let targets = Targets::default().with(ControlKey::VIBRATO, d * amount);
        let mut gesture = Gesture::new(t0, t1, rise, fall, 4.0, targets).label("vibrato");
        gesture.vibrato_scale = Some(c.style.depth * c.depth * amount);
        gesture
    };
    if c.style != VibratoStyle::PLAIN {
        // The voice averages targets against a resting weight of 0.05. Ramping a lone
        // weight to 4 already gives 93% of its depth at the vowel onset (80 ms into
        // a 300 ms ramp). Crossfade from straight tone so the depth follows the ramp.
        // Ease that zero target in too, as the preceding vowel may still be vibrating.
        out.push(vib(start, start, 0.06, ramp, 0.0));
    }
    let g = c.style.growth;
    if g > 0.0 && end > full {
        // growth: a crossfade from (1 − g) of the depth, as the bloom ends, to all of it at the end
        out.push(vib(full, full, ramp, end - full, 1.0 - g));
        out.push(vib(end, end, end - full, rout, 1.0));
    } else {
        out.push(vib(full, end, ramp, rout, 1.0));
    }
    if let Some(cut) = c.cut {
        // the wave crossfades to none over VIBRATO_FADE and stays off through the ornament
        out.push(vib(cut, b, VIBRATO_FADE, 0.03, 0.0));
    }
    let (r, q) = (c.style.rate, c.style.quicken);
    if r != 1.0 || q > 0.0 {
        let rate = |x: f64| Targets::default().with(ControlKey::VIBRATO_RATE, x);
        if q > 0.0 && end - full >= VIBRATO_QUICKEN_LEN + VIBRATO_QUICKEN_ROOM {
            out.push(Gesture::new(start, end - VIBRATO_QUICKEN_LEN, 0.05, VIBRATO_QUICKEN_LEN, VIBRATO_RATE_STRENGTH, rate(r)).label("vibrato rate"));
            out.push(Gesture::new(end, end, VIBRATO_QUICKEN_LEN, rout, VIBRATO_RATE_STRENGTH, rate(r * (1.0 + q))).label("vibrato rate"));
        } else {
            out.push(Gesture::new(start, end, 0.05, rout, VIBRATO_RATE_STRENGTH, rate(r)).label("vibrato rate"));
        }
    }
}

// ---- pitch ornaments (enka, kayōkyoku) ----
// The teaching sources describe these in words only; every number below is a starting value, to
// be tuned by ear.

/// Kobushi at amount 1: the turn's peak excursion (semitones), as measured in the voice's f0.
pub const KOBUSHI_ST: f64 = 2.0;
/// A kobushi turn lasts this long (s), at most [`KOBUSHI_SHARE`] of its vowel. A guess.
pub const KOBUSHI_LEN: f64 = 0.18;
/// ... at most this share of the vowel's span.
pub const KOBUSHI_SHARE: f64 = 0.45;
/// ... and ends this long before the vowel does (s), back at the note before the note changes.
pub const KOBUSHI_END: f64 = 0.05;
/// Only a vowel at least this long (s), followed by another note of its phrase, can carry one.
pub const KOBUSHI_MIN_SPAN: f64 = 0.35;
/// Shakuri at amount 1: how far below the note (semitones) the vowel starts. A guess.
pub const SHAKURI_ST: f64 = 1.5;
/// The slide up to the note takes this long (s), at most [`SHAKURI_SHARE`] of the vowel. A guess.
pub const SHAKURI_LEN: f64 = 0.12;
/// ... at most this share of the vowel's span.
pub const SHAKURI_SHARE: f64 = 0.4;
/// The shakuri's low pitch is held from this long (s) before the phrase's first consonant, so the
/// voice is down there when it starts.
const SHAKURI_LEAD: f64 = 0.06;
/// The phrase's first vowel must be at least this long (s) for a shakuri.
pub const SHAKURI_MIN_SPAN: f64 = 0.25;
/// Fall at amount 1: how far the pitch drops (semitones) by the time the voice ends. A guess.
pub const FALL_ST: f64 = 3.0;
/// The drop takes the vowel's last this-long (s), at most [`FALL_SHARE`] of it. A guess.
pub const FALL_LEN: f64 = 0.18;
/// ... at most this share of the vowel's span.
pub const FALL_SHARE: f64 = 0.35;
/// The phrase's last vowel must be at least this long (s) for a fall.
pub const FALL_MIN_SPAN: f64 = 0.3;
/// The fallen pitch is held this long past the vowel's end (s), through the coda and the breath's
/// release, so the voice dies low instead of drifting back.
pub const FALL_HOLD: f64 = 0.15;
/// Late vibrato at amount 1 starts this share of the way into the vowel (3/4: three straight beats
/// of four, the wave on the last).
pub const VIBRATO_LATE_SHARE: f64 = 0.75;
/// A held vowel's vibrato fades out over this long (s) before a kobushi turn or a fall's drop
/// begins, so the ornament's pitch shape is clean. A crossfade to a zero-depth gesture: the depth
/// falls linearly in the crossfade, not the near-step a fading weighted mean would give.
pub const VIBRATO_FADE: f64 = 0.1;
/// ... and a vibrato with less than this long (s) between the start of its bloom and the start of
/// its fade is left out.
pub const VIBRATO_MIN_COURSE: f64 = 0.15;
/// [`VibratoStyle::quicken`] rises over the vowel's last this-long (s) of vibrato...
pub const VIBRATO_QUICKEN_LEN: f64 = 0.4;
/// ... on a vowel with at least this long (s) of full vibrato before that (a few cycles).
pub const VIBRATO_QUICKEN_ROOM: f64 = 0.5;
/// Per-note variety at [`SongOptions::vibrato_shape`] 1: each held vowel's onset delay and depth
/// differ by up to this share, a fixed function of the note (its index and pitch), so consecutive
/// long notes do not start their wave alike.
pub const VIBRATO_VARIETY: f64 = 0.1;
/// The vibrato's rate multiplier's strength (bounded blend: full from 2).
const VIBRATO_RATE_STRENGTH: f64 = 2.0;

/// The note's own pitch gesture's strength (the planner's, `planner::plan_timed`): an ornament's
/// F0 is a weighted mean with it.
const NOTE_PITCH_STRENGTH: f64 = 6.0;
/// The first vowel has a longer correction than a connected step.
pub(crate) const ENTRY_INTONATION: (f64, f64) = (0.045, 0.115);
/// The kobushi and shakuri gestures' strength: equal to the note's, so the blended pitch is close to
/// linear in the gesture's raised-cosine activation (a smooth bump, a smooth slide), and the target
/// is set past the wanted pitch to make up for the mean ([`blend_target`]).
const ORNAMENT_STRENGTH: f64 = 6.0;
/// The fallen pitch's hold past the vowel's end, and the shakuri's low start before the vowel: as
/// strong as a bend, at the pitch itself, so it wins where the vowel's own pitch is not there. (The drop itself is an [`ORNAMENT_STRENGTH`] gesture with a compensated
/// target that lets go with the vowel's pitch, so the two keep their mean at the fallen pitch.)
const HOLD_STRENGTH: f64 = 30.0;
/// The voice's pitch glide (a 30 ms lag under a score) takes the top off a 0.18 s turn: its target
/// excursion is the wanted one over this. Measured on the male voice, vibrato and drift off (see
/// tests/sung_ornaments.rs).
const KOBUSHI_GLIDE_GAIN: f64 = 0.89;
/// ... and makes the turn come back late: the gesture ends this much earlier (s) than the turn is
/// heard to end ([`KOBUSHI_END`] before the vowel's end), so the f0 is back within 0.3 st by then.
/// Measured as [`KOBUSHI_GLIDE_GAIN`].
const KOBUSHI_GLIDE_LEAD: f64 = 0.035;

/// A style's ornaments 0..1 (see [`SongOptions::kobushi`] and the rest).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ornaments {
    pub kobushi: f64,
    pub shakuri: f64,
    pub fall: f64,
    pub vibrato_late: f64,
}

/// The styles, in the order the UI lists them.
pub const STYLES: [&str; 10] = ["speech", "choral", "classical", "pop", "kayo", "enka", "opera", "sacred", "solo", "anime"];

/// Initial knob positions shared by the web singer and `render notes`. Style alone still
/// selects just the posture, ornaments and register/vibrato curves in an existing score.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SingerPreset {
    pub natural: f64,
    pub support: f64,
    pub openness: f64,
    pub accent: f64,
    pub posture: f64,
    pub register: f64,
    pub pitch_adapt: f64,
    pub vibrato_pulse: f64,
    pub vibrato_shape: f64,
    pub catch_breath: f64,
    /// the voice's own (`VoiceSource`): real lungs, how much a note outside the range shows and how unsteady the voice is. A
    /// trained style hides them, a pop or enka singer uses them. (Not `inhale`: no style is heard to breathe in unasked.)
    pub lungs: f64,
    pub strain: f64,
    pub raw: f64,
}

/// Musical starting points, not measurements of particular singers. Keep a mixed register
/// above the break to avoid losing the upper partials, especially in the brighter styles.
pub fn singer_preset(style: &str) -> SingerPreset {
    let solo = SingerPreset {
        natural: 1.0, support: 0.85, openness: 0.65, accent: 0.35, posture: 0.9,
        register: 0.45, pitch_adapt: 0.8, vibrato_pulse: 0.55, vibrato_shape: 1.0, catch_breath: 0.4,
        lungs: 1.0, strain: 0.3, raw: 0.3,
    };
    match style {
        "solo" => solo,
        "choral" => SingerPreset { openness: 0.85, accent: 0.15, register: 0.65, vibrato_pulse: 0.25, catch_breath: 0.3, raw: 0.2, ..solo },
        "classical" => SingerPreset { support: 1.0, openness: 0.9, accent: 0.2, register: 0.55, pitch_adapt: 1.0, vibrato_pulse: 0.7, strain: 0.2, raw: 0.2, ..solo },
        "pop" => SingerPreset { support: 0.75, openness: 0.45, accent: 0.7, register: 0.35, pitch_adapt: 0.65, vibrato_pulse: 0.35, strain: 0.6, raw: 0.5, ..solo },
        "kayo" => SingerPreset { openness: 0.55, accent: 0.45, register: 0.4, pitch_adapt: 0.7, strain: 0.45, raw: 0.4, ..solo },
        "enka" => SingerPreset { support: 1.0, openness: 0.7, posture: 1.0, register: 0.3, vibrato_pulse: 0.8, catch_breath: 0.55, strain: 0.5, raw: 0.5, ..solo },
        "opera" => SingerPreset { support: 1.0, openness: 1.0, accent: 0.25, posture: 1.0, pitch_adapt: 1.0, vibrato_pulse: 0.9, catch_breath: 0.55, strain: 0.15, raw: 0.15, ..solo },
        "sacred" => SingerPreset { support: 0.95, openness: 0.8, accent: 0.1, register: 0.6, pitch_adapt: 0.95, vibrato_pulse: 0.35, catch_breath: 0.35, strain: 0.2, raw: 0.15, ..solo },
        "anime" => SingerPreset { openness: 0.5, accent: 0.8, posture: 1.0, register: 0.35, vibrato_pulse: 0.3, catch_breath: 0.3, strain: 0.6, raw: 0.4, ..solo },
        _ => SingerPreset { posture: 1.0, ..Default::default() },
    }
}

/// A style's own ornaments: "enka" a strong kobushi and shakuri and a vibrato held back a little;
/// "kayo" (kayōkyoku) a light kobushi and a vibrato held back to the end of a long note;
/// "anime" a short scoop and a straight attack before the vibrato. Starting values.
pub fn style_ornaments(style: &str) -> Ornaments {
    match style {
        "enka" => Ornaments { kobushi: 0.7, shakuri: 0.5, fall: 0.0, vibrato_late: 0.4 },
        "kayo" => Ornaments { kobushi: 0.25, shakuri: 0.4, fall: 0.0, vibrato_late: 0.75 },
        "anime" => Ornaments { shakuri: 0.2, vibrato_late: 0.45, ..Default::default() },
        _ => Ornaments::default(),
    }
}

/// A style's vibrato over a held note ([`SongOptions::vibrato_shape`]): its depth and rate as
/// factors on the song's (`vibrato` cents, `VoiceSource::vibrato_rate`), how much it grows through
/// the note (`growth`: the depth is 1 − growth of its target when the bloom ends and reaches it at
/// the vowel's end) and how much its rate quickens over the vowel's last [`VIBRATO_QUICKEN_LEN`]
/// (`quicken`: to 1 + quicken of the style's rate).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VibratoStyle {
    pub depth: f64,
    pub rate: f64,
    pub growth: f64,
    pub quicken: f64,
}

impl VibratoStyle {
    /// Today's vibrato: the song's depth and rate, no growth, no quickening.
    pub const PLAIN: VibratoStyle = VibratoStyle { depth: 1.0, rate: 1.0, growth: 0.0, quicken: 0.0 };
}

/// A style's own vibrato at [`SongOptions::vibrato_shape`] 1. A guess, from the singing literature:
/// operatic vibrato is about ±60–100 cents at 5.5–6.5 Hz, its rate rising some 10–15 % over a
/// note's last cycles (Prame 1994); choral singing holds it back; popular styles are narrower and
/// slower and come in late; enka is wide and slow and deepens through the note.
///
/// | style | depth × | rate × | growth | quickening |
/// |---|---|---|---|---|
/// | speech (and any other) | 1 | 1 | 0 | 0 |
/// | classical | 1.3 | 0.97 | 0.2 | 0.10 |
/// | choral | 0.6 | 0.95 | 0.1 | 0.05 |
/// | pop | 0.8 | 0.92 | 0.3 | 0 |
/// | kayo | 1.0 | 0.90 | 0.4 | 0 |
/// | enka | 1.5 | 0.85 | 0.5 | 0 |
/// | opera | 1.65 | 0.98 | 0.15 | 0.12 |
/// | sacred | 0.75 | 0.94 | 0.2 | 0.04 |
/// | solo | 1.0 | 0.96 | 0.25 | 0.06 |
/// | anime | 0.65 | 1.05 | 0.4 | 0.04 |
pub fn style_vibrato(style: &str) -> VibratoStyle {
    let v = |depth, rate, growth, quicken| VibratoStyle { depth, rate, growth, quicken };
    match style {
        "classical" => v(1.3, 0.97, 0.2, 0.10),
        "choral" => v(0.6, 0.95, 0.1, 0.05),
        "pop" => v(0.8, 0.92, 0.3, 0.0),
        "kayo" => v(1.0, 0.90, 0.4, 0.0),
        "enka" => v(1.5, 0.85, 0.5, 0.0),
        "opera" => v(1.65, 0.98, 0.15, 0.12),
        "sacred" => v(0.75, 0.94, 0.2, 0.04),
        "solo" => v(1.0, 0.96, 0.25, 0.06),
        "anime" => v(0.65, 1.05, 0.4, 0.04),
        _ => VibratoStyle::PLAIN,
    }
}

/// The vibrato a song sings at `shape` 0..1 (NaN 0): from today's (0) to the style's own (1), the
/// factors interpolated (1 + shape·(f − 1)), growth and quickening times shape.
pub fn shaped_vibrato_style(style: &str, shape: f64) -> VibratoStyle {
    let x = unit(shape);
    if x <= 0.0 {
        return VibratoStyle::PLAIN;
    }
    let s = style_vibrato(style);
    VibratoStyle { depth: 1.0 + x * (s.depth - 1.0), rate: 1.0 + x * (s.rate - 1.0), growth: x * s.growth, quicken: x * s.quicken }
}

/// The ornaments a song sings: each option that is set (NaN is 0, clamped to 0..1), else the
/// style's own.
fn song_ornaments(o: &SongOptions) -> Ornaments {
    let s = style_ornaments(&o.style);
    let pick = |x: Option<f64>, d: f64| match x {
        None => d,
        Some(v) if v.is_nan() => 0.0,
        Some(v) => v.clamp(0.0, 1.0),
    };
    Ornaments { kobushi: pick(o.kobushi, s.kobushi), shakuri: pick(o.shakuri, s.shakuri), fall: pick(o.fall, s.fall), vibrato_late: pick(o.vibrato_late, s.vibrato_late) }
}

/// The F0 target (Hz) a gesture of `strength` needs so that its weighted mean with the note's own
/// pitch gesture (at `hz`, strength [`NOTE_PITCH_STRENGTH`]) is `st` semitones from the note.
fn blend_target(hz: f64, st: f64, strength: f64) -> f64 {
    let want = hz * crate::math::pow(2.0, st / 12.0);
    hz + (want - hz) * (NOTE_PITCH_STRENGTH + strength) / strength
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SungNote {
    pub midi: f64,
    /// length in beats
    pub beats: f64,
    pub syl: Syllable,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SongOptions {
    pub body: BodyMix,
    pub bpm: f64,
    /// plan time of the first note's beat (its onset consonants come before)
    pub t0: f64,
    /// vibrato depth (cents) on held vowels
    pub vibrato: f64,
    /// 0..1: prepare and settle a change of pitch, and shape the breath within
    /// each sustained syllable. Hosts pair this with VoiceSource::natural.
    #[serde(default)]
    pub natural: f64,
    /// breath support 0..1: how much of the phrase-level pressure curve is applied (0 = the flat breath)
    #[serde(default)]
    pub support: f64,
    /// vowel openness 0..1: how far the jaw is kept open (it carries the tongue down: close vowels open toward the near-close vowel) and open vowels opened taller (`sung_vowel_artic`; 0 = the spoken vowels)
    #[serde(default)]
    pub openness: f64,
    /// beats in a bar (4 for 4/4, 3 for 3/4, 6 for 6/8 counted in eighths; a note's `beats` are in the same unit); 0 = no bars, no metrical accent
    #[serde(default)]
    pub meter: f64,
    /// where in its bar the call's first note starts, in beats after the bar line (0 = on the downbeat)
    #[serde(default)]
    pub bar_pos: f64,
    /// metrical accent 0..1: how much more pressure the strong beats' vowels start with (0 = none)
    #[serde(default)]
    pub accent: f64,
    /// the resonance posture's style ([`STYLES`], [`style_posture`]) with its own ornaments
    /// ([`style_ornaments`]). Empty, "speech" or unknown names keep the vowels' own posture.
    #[serde(default)]
    pub style: String,
    /// how much of the style's posture 0..1 (None = 1)
    #[serde(default)]
    pub posture: Option<f64>,
    /// 0..1: a faintly open velum on the vowels (port 0.1 cm² at 1), whatever the style
    #[serde(default)]
    pub nasal: f64,
    /// kobushi 0..1: one quick turn of the pitch (up and back, or down before a rising note) near
    /// the end of each phrase's longest held vowel; None = the style's own ([`style_ornaments`]),
    /// Some(0) = none
    #[serde(default)]
    pub kobushi: Option<f64>,
    /// shakuri 0..1: each phrase's first vowel starts below its note and slides up to it; None = the
    /// style's own
    #[serde(default)]
    pub shakuri: Option<f64>,
    /// fall 0..1: each phrase's last vowel drops off its note as the voice ends; None = the style's own
    #[serde(default)]
    pub fall: Option<f64>,
    /// 0..1: a held vowel's vibrato starts later, up to 3/4 of the way in at 1; None = the style's own
    #[serde(default)]
    pub vibrato_late: Option<f64>,
    /// head register 0..1: how far a note above the passaggio ([`passaggio`]) goes toward head voice
    /// (0 = chest voice on every note, as before)
    #[serde(default)]
    pub register: f64,
    /// 0..1: the vowel's shape follows the pitch ([`PitchAdapt`]): its F1 kept at or above f0, and
    /// the style's covered or open sound above the passaggio (0 = the vowels as they are)
    #[serde(default)]
    pub pitch_adapt: f64,
    /// 0..1: a breath caught between phrases. Where another phrase of this call follows with less
    /// silence than the breath needs, the phrase's last sound ends early, so the breath is off for
    /// `catch_breath` × [`CATCH_BREATH_GAP`] before the next phrase comes in on its own time (the
    /// air is stolen from the note before, as singers do). A run of notes with no phrase end longer
    /// than [`AUTO_BREATH_MAX`] also gets breath points of its own ([`auto_breath_points`]).
    /// 0 = the plan as before
    #[serde(default)]
    pub catch_breath: f64,
    /// Match the singer's finite lungs when spacing automatic catch breaths.
    /// Zero (also when omitted) keeps the six-second rule.
    #[serde(default)]
    pub lungs: f64,
    /// 0..1: a held vowel's vibrato takes the style's character ([`style_vibrato`]): its depth and
    /// rate, its growth through the note and its quickening at the end, and a little variety from
    /// note to note. 0 = the vibrato as before
    #[serde(default)]
    pub vibrato_shape: f64,
}

/// The silence a catch breath takes at `catch_breath` 1 (s): the BREATH key is 0 this long between
/// the phrases. A quick sung breath; with the voice's lungs on it gives back about 0.65 L. A guess.
pub const CATCH_BREATH_GAP: f64 = 0.3;
/// The catch takes at most this share of the phrase's last vowel ...
pub const CATCH_BREATH_SHARE: f64 = 0.4;
/// ... and none from a vowel shorter than this (s): a phrase ending on a quick note runs on.
pub const CATCH_BREATH_MIN_VOWEL: f64 = 0.25;

// ---- automatic breath points (only with `catch_breath` > 0)

/// With catch breaths on, a run of notes with no phrase end (no punctuation in the lyrics) sung for
/// longer than this (s, from its first note's start to its last note's end) is split by a breath
/// after one of its notes, as if that syllable ended a phrase; again on what is left. A light
/// catch in natural singing gives the end of the run a little leeway (see below). With the lungs
/// on, a 6 s phrase at ~190 cm³/s spends a quarter of the man's vital capacity. Only a full
/// catch with a long enough vowel and a deep breath can give that much back.
pub const AUTO_BREATH_MAX: f64 = 6.0;
/// ... and neither piece of a split is shorter than this (s): a singer doesn't breathe after two
/// notes. A guess.
pub const AUTO_BREATH_MIN: f64 = 2.0;
/// Notes this close to the longest candidate (a share of its length) count as equally long: among
/// them a note followed by a bar line wins, then the later one. A guess.
const AUTO_BREATH_NEAR: f64 = 0.1;

/// Estimated sung flow (cm³/s), the scale of the sustained-phrase test.
/// The actual volume still comes only from the acoustic network.
const SUNG_FLOW: f64 = 190.0;

/// Seconds of song in reserve and seconds recovered per second of deep inhalation.
/// A run short enough for one breath keeps its ordinary phrasing.
fn breath_budget(o: &SongOptions, duration: f64) -> (f64, f64) {
    let lungs = unit(o.lungs) * unit(o.natural);
    let catch = unit(o.catch_breath) * CATCH_BREATH_GAP;
    if lungs == 0.0 || catch <= LUNG_REACTION || duration <= AUTO_BREATH_MAX {
        return (f64::INFINITY, 0.0);
    }
    let k = o.body.body().scale;
    let seconds_per_cc = k * k * k / SUNG_FLOW;
    let full = (LUNG_FULL - LUNG_DEEP_AT) * LUNG_VC * seconds_per_cc / lungs;
    // The lung setting changes capacity, but a given flow replaces the same volume.
    (full, LUNG_INHALE * LUNG_INHALE_DEEP * seconds_per_cc)
}

/// Automatic catches inside phrases, as sorted indices of the notes to breathe after.
/// A long song may need a breath sooner than [`AUTO_BREATH_MAX`] when a previous
/// phrase has left the singer short of air. A candidate ends its word (or is the last
/// note of a melisma on a word's last syllable), is not followed by a melisma, has a vowel long
/// enough to give up a catch breath ([`CATCH_BREATH_MIN_VOWEL`], estimated as the catch breath
/// measures it), and leaves both pieces at least [`AUTO_BREATH_MIN`] with the first at most
/// [`AUTO_BREATH_MAX`]. With finite lungs a long run prefers boundaries the singer can
/// reach and where the next consonant leaves time to inhale. A written phrase end
/// stays in place and buys only as much air as its gap allows. Among those the longest
/// note wins (see [`AUTO_BREATH_NEAR`]). A run with no word end that qualifies takes
/// any boundary that does otherwise; one with none is left alone.
pub fn auto_breath_points(notes: &[SungNote], o: &SongOptions) -> Vec<usize> {
    let mut out = Vec::new();
    // (a NaN setting is off: it fails `> 0.0`)
    if o.catch_breath.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) || notes.len() < 2 || o.bpm.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) {
        return out;
    }
    let beat = 60.0 / o.bpm;
    // each note's start (s, from the call's first beat) and position in the bar's beats
    let mut times = Vec::with_capacity(notes.len() + 1);
    let mut beat_pos = Vec::with_capacity(notes.len() + 1);
    let (mut t, mut bp) = (0.0, o.bar_pos);
    for n in notes {
        times.push(t);
        beat_pos.push(bp);
        t += n.beats * beat;
        bp += n.beats;
    }
    times.push(t);
    beat_pos.push(bp);
    let on_bar = |k: usize| o.meter > 0.0 && {
        let p = beat_pos[k].rem_euclid(o.meter);
        p < 1e-6 || o.meter - p < 1e-6
    };
    let len = |k: usize| times[k + 1] - times[k];
    // the vowel a catch breath would take its air from, as `plan_song` measures it (before any
    // squeeze of the consonants)
    let duration = |segments: &[Segment]| segments.iter().fold(0.0, |sum, c| sum + c.dur.unwrap_or_else(|| cdur(&c.ipa, o.body, 0.8)));
    let vowel = |k: usize| {
        let d = len(k);
        d - js_min(0.12, 0.3 * d) + vowel_lead(&notes[k].syl) - duration(&last_of_chain(notes, k).coda)
    };
    let word_end = |k: usize| notes[k].syl.word_end || (melisma(&notes[k].syl) && last_of_chain(notes, k).word_end);
    // A light catch is a preference, not a deadline to interrupt a word.
    // Allow up to the unused part of a full catch at the end of the run.
    // Punctuation, a full catch and the maximum length before a split stay put.
    let grace = CATCH_BREATH_GAP * unit(o.natural) * (1.0 - unit(o.catch_breath));
    // A 120 ms catch at the default setting buys at most 80 ms of inflow.
    // Spend the air above the deep-breath region first, in seconds of song.
    // A rest starts a new call. Punctuation inside it only allows a quick catch.
    let (full, recovery) = breath_budget(o, t);
    let catch = unit(o.catch_breath) * CATCH_BREATH_GAP;
    // Approximate plan_song's gap before consonant squeezing. The next onset's
    // voice lag comes from the previous vowel, so only the onset itself costs air time.
    let refill = |k: usize| {
        let next = &notes[k + 1].syl;
        let v = vowel(k);
        if v < CATCH_BREATH_MIN_VOWEL {
            return 0.0;
        }
        let onset = duration(&next.onset) + if onglide(&next.nucleus.ipa).is_some() { MEDIAL_GLIDE } else { 0.0 };
        let room = js_min(0.12, 0.3 * len(k)) + CATCH_BREATH_SHARE * v - onset - BREATH_RAMP_IN - SUNG_BREATH_TAIL;
        js_max(0.0, js_min(catch, room) - LUNG_REACTION) * recovery
    };
    let after_catch = |air: f64, from: usize, k: usize| js_min(full, js_max(0.0, air - (times[k + 1] - times[from])) + refill(k));
    let budgeted = t > full && t > AUTO_BREATH_MAX + grace;
    let mut air = if budgeted { full } else { f64::INFINITY };
    let mut a = 0;
    while a < notes.len() {
        let mut b = a;
        while b < notes.len() - 1 && !notes[b].syl.phrase_end {
            b += 1;
        }
        // split the run a..=b piece by piece
        let mut from = a;
        let mut limit = air.clamp(AUTO_BREATH_MIN, AUTO_BREATH_MAX);
        while times[b + 1] - times[from] > limit + grace {
            let fits = |k: usize| {
                let (first, rest) = (times[k + 1] - times[from], times[b + 1] - times[k + 1]);
                (AUTO_BREATH_MIN..=AUTO_BREATH_MAX).contains(&first) && rest >= AUTO_BREATH_MIN && !melisma(&notes[k + 1].syl) && vowel(k) >= CATCH_BREATH_MIN_VOWEL
            };
            let within = (from..b).take_while(|&k| times[k + 1] - times[from] <= AUTO_BREATH_MAX);
            let mut cands: Vec<usize> = within.clone().filter(|&k| fits(k) && word_end(k)).collect();
            if cands.is_empty() {
                cands = within.filter(|&k| fits(k)).collect();
            }
            if budgeted && !cands.is_empty() {
                // When none is in reach, use the earliest eligible word end.
                let first = cands[0];
                cands.retain(|&k| k == first || times[k + 1] - times[from] <= limit);
                // A long consonant can use up the bar-line catch. Prefer a close
                // alternative that actually leaves time to inhale.
                let best = cands.iter().map(|&k| refill(k)).fold(0.0, js_max);
                cands.retain(|&k| refill(k) >= (1.0 - AUTO_BREATH_NEAR) * best);
            }
            let Some(longest) = cands.iter().map(|&k| len(k)).reduce(js_max) else { break };
            let near: Vec<usize> = cands.into_iter().filter(|&k| len(k) >= (1.0 - AUTO_BREATH_NEAR) * longest).collect();
            let k = near.iter().rev().find(|&&k| on_bar(k + 1)).copied().unwrap_or(near[near.len() - 1]);
            out.push(k);
            if budgeted {
                air = after_catch(air, from, k);
                limit = air.clamp(AUTO_BREATH_MIN, AUTO_BREATH_MAX);
            }
            from = k + 1;
        }
        if budgeted && b + 1 < notes.len() {
            air = after_catch(air, from, b);
        }
        a = b + 1;
    }
    out
}

// ---- register and the passaggio

/// The passaggio zone (MIDI centre, semitones wide) where an adult male's voice goes from chest to
/// head: Miller's baritone zona di passaggio is B3-E4, so D4 and 7 semitones. A guess.
const PASSAGGIO_MALE: (f64, f64) = (62.0, 7.0);
/// A woman's (her lower passaggio around E4-G4 and the upper an octave above; the one where the
/// voice lightens for good is placed at F#4). A guess.
const PASSAGGIO_FEMALE: (f64, f64) = (66.0, 8.0);
/// A child's, a little higher still. A guess.
const PASSAGGIO_CHILD: (f64, f64) = (67.0, 8.0);
/// The centre moves up to this far (semitones) by the note before's register: up after a chest note,
/// down after a head one, so a voice holds its register a little longer going each way
/// (hysteresis). A guess. The shift is in proportion (+1 after chest, 0 after a note half-way, −1
/// after full head): switched at half-way, a sweep jumped from 0.50 to 0.99 in one semitone, its own
/// break (level +4.4, the 2-5 kHz band −7.4 dB more than the chest sweep's step).
const PASSAGGIO_HYSTERESIS: f64 = 1.0;
/// The register gesture's strength: the register blends bounded (`min(1, w/2)` of its value), so at
/// 4 a gesture is fully there from half its ramp, and two neighbours cross-fading never dip.
const REGISTER_STRENGTH: f64 = 4.0;
/// ... and its ramps (s), in and out: a note's register cross-fades into the next one's over this
/// long, centred where the next note's sound begins.
const REGISTER_RAMP: f64 = 0.06;

/// A voice's passaggio, where its register changes (see [`passaggio`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Passaggio {
    /// the zone's centre (MIDI)
    pub centre: f64,
    /// its width (semitones)
    pub width: f64,
}

/// A style's shift of the passaggio's centre (semitones) and its direction of the sound above it
/// (`PitchAdapt::cover`: > 0 covered, < 0 open). Classical: the plain centre, covered; choral lightens
/// 2 semitones early, covered a little less; pop and enka carry chest (and mix) 3 semitones higher,
/// pop open, enka a little covered; kayōkyoku 1 higher, half open. Starting values.
pub fn style_register(style: &str) -> (f64, f64) {
    match style {
        "classical" => (0.0, 1.0),
        "choral" => (-2.0, 0.7),
        "pop" => (3.0, -1.0),
        "kayo" => (1.0, -0.5),
        "enka" => (3.0, 0.3),
        "opera" => (0.5, 1.0),
        "sacred" => (-1.5, 0.8),
        "solo" => (0.0, 0.35),
        "anime" => (2.0, -0.8),
        _ => (0.0, 0.0),
    }
}

/// The passaggio of a body (blended between the presets by its weights, lower for longer folds: a
/// bass turns over before a tenor; moved with the comfortable range, [`BodyMix::range_shift`]) singing in a style.
pub fn passaggio(body: BodyMix, style: &str) -> Passaggio {
    let (mut centre, mut width) = (0.0, 0.0);
    for (b, w) in body.weights() {
        let (c, wd) = match b.as_str() {
            "female" => PASSAGGIO_FEMALE,
            "child" => PASSAGGIO_CHILD,
            _ => PASSAGGIO_MALE,
        };
        centre += w * c;
        width += w * wd;
    }
    Passaggio { centre: centre + body.traits.folds_shift() + body.range_shift() + style_register(style).0, width }
}

/// 0..1, NaN 0.
fn unit(x: f64) -> f64 {
    if x.is_nan() { 0.0 } else { x.clamp(0.0, 1.0) }
}

/// How far toward head voice (0..`register`) a note at `midi` goes: `register` times a smoothstep
/// across the passaggio, its centre moved by the note before's register (`prev`, None for a
/// phrase's first note): [`PASSAGGIO_HYSTERESIS`] up after a chest note, as far down after a full
/// head one, in proportion between.
pub fn head_ness(register: f64, midi: f64, p: Passaggio, prev: Option<f64>) -> f64 {
    let r = unit(register);
    if r <= 0.0 {
        return 0.0;
    }
    let centre = p.centre + prev.map_or(0.0, |q| PASSAGGIO_HYSTERESIS * (1.0 - 2.0 * q / r).clamp(-1.0, 1.0));
    r * smoothstep(centre - 0.5 * p.width, centre + 0.5 * p.width, midi)
}

/// A note's register gesture over a to b (s): fully there from a to b, cross-fading over
/// [`REGISTER_RAMP`] centred on each end.
fn register_gesture(a: f64, b: f64, r: f64) -> Gesture {
    let h = 0.5 * REGISTER_RAMP;
    let (t0, t1) = if b - a >= REGISTER_RAMP { (a + h, b - h) } else { (0.5 * (a + b), 0.5 * (a + b)) };
    Gesture::new(t0, t1, REGISTER_RAMP, REGISTER_RAMP, REGISTER_STRENGTH, Targets::default().with(ControlKey::REGISTER, r)).label("register")
}

/// The pitch adaptation a song or a live note plans with, None at amount 0.
pub fn pitch_adapt(amount: f64, body: BodyMix, style: &str) -> Option<PitchAdapt> {
    let a = unit(amount);
    (a > 0.0).then(|| {
        let p = passaggio(body, style);
        PitchAdapt { amount: a, centre: p.centre, width: p.width, cover: style_register(style).1 }
    })
}

/// Larynx height (cm) the choral posture pulls every vowel to: the vowels' own are +0.06..+0.8.
/// Adult male, transfer function: lowered alone it takes F1 −2..−5 %, F2 −1..−6 %, F4 −230..−320 Hz.
const CHORAL_LARYNX: f64 = -0.4;
/// The tongue root forward (cm) in the choral and classical postures: alone it does little (the
/// ring band ±1 dB), with the lowered larynx it helps a little.
const SUNG_ROOT: f64 = 0.3;
/// The choral epilarynx narrowing.
const CHORAL_EPILARYNX: f64 = 0.6;
/// The classical larynx: alone F2 −4..−9 %, F4 −380..−420 Hz.
const CLASSICAL_LARYNX: f64 = -0.8;
/// The classical epilarynx narrowing.
const CLASSICAL_EPILARYNX: f64 = 0.8;
/// Pop's larynx: at rest, neither raised nor lowered ("natural", as one teacher has it), pulled most of the way
/// ([`POP_PULL`]) from each vowel's own (+0.06..+0.8). At +0.6 (another's "high larynx and hyoid, thin and
/// bright") a man's vowels and ring were at a woman's, and nothing but the pitch told them apart.
const POP_LARYNX: f64 = 0.0;
const POP_PULL: f64 = 0.8;
/// Pop's ring (kayōkyoku's too, which goes only half-way to that larynx).
const POP_EPILARYNX: f64 = 0.65;
/// Enka: an open throat (the larynx a little low, the root forward) with a forward, bright ring.
const ENKA_LARYNX: f64 = -0.2;
const ENKA_ROOT: f64 = 0.2;
const ENKA_EPILARYNX: f64 = 0.6;
/// The velum port (cm²) at `nasal` 1: at rest it is −0.15 (closed); 0.05 already puts a nasal
/// pole-zero pair in /i/ (a peak near 1 kHz, the level −1..−3 dB), 0.15 is plainly nasal.
const NASAL_PORT: f64 = 0.1;

/// A style's sung resonance posture at `amount` 0..1 (NaN is 0), which scales its pull, root and
/// epilarynx, with `nasal` 0..1 (NaN is 0) opening the velum on the vowels whatever the style:
/// - "choral": the larynx lowered to [`CHORAL_LARYNX`] for every vowel, the root [`SUNG_ROOT`]
///   forward, the epilarynx [`CHORAL_EPILARYNX`]: the ring band +6..+12 dB, F4 3.0-3.3 kHz.
/// - "classical": [`CLASSICAL_LARYNX`], the root, [`CLASSICAL_EPILARYNX`]: +6..+11 dB, F3 2.1-2.6
///   and F4 2.8-3.0 kHz, the singer's formant cluster.
/// - "pop": the larynx pulled [`POP_PULL`] of the way to [`POP_LARYNX`], [`POP_EPILARYNX`]: the ring
///   band +4..+8 dB, F4 3.2-3.4 kHz in a man.
/// - "kayo" (kayōkyoku): half of the way, the root a little forward, [`POP_EPILARYNX`].
/// - "enka": [`ENKA_LARYNX`] for every vowel, the root [`ENKA_ROOT`] forward, [`ENKA_EPILARYNX`].
/// - "solo" and "opera": more ring than choral singing (Rossing, Sundberg & Ternström,
///   1986, PMID 3722607). The amounts are design choices, as are the more restrained
///   sacred solo and the brighter, higher-larynx "anime" voice.
/// - "", "speech" or anything else: nothing.
///
/// (Measured against the plain sung vowel, adult male, transfer function: see tests/sung_posture.rs.)
///
/// None when there is nothing to change (no style, or amount 0, and no nasal), so the plan is the
/// one without.
pub fn style_posture(style: &str, amount: f64, nasal: f64) -> Option<SungPosture> {
    let unit = |x: f64| if x.is_nan() { 0.0 } else { x.clamp(0.0, 1.0) };
    let (a, n) = (unit(amount), unit(nasal));
    let (larynx, pull, root, epilarynx) = match style {
        "choral" => (CHORAL_LARYNX, 1.0, SUNG_ROOT, CHORAL_EPILARYNX),
        "classical" => (CLASSICAL_LARYNX, 1.0, SUNG_ROOT, CLASSICAL_EPILARYNX),
        "pop" => (POP_LARYNX, POP_PULL, 0.0, POP_EPILARYNX),
        "kayo" => (POP_LARYNX, 0.5, 0.1, POP_EPILARYNX),
        "enka" => (ENKA_LARYNX, 1.0, ENKA_ROOT, ENKA_EPILARYNX),
        "opera" => (CLASSICAL_LARYNX, 1.0, SUNG_ROOT, 0.82),
        "sacred" => (-0.55, 1.0, SUNG_ROOT, 0.66),
        "solo" => (-0.7, 0.9, 0.5, 0.76),
        "anime" => (0.25, 0.65, 0.0, 0.68),
        _ => (0.0, 0.0, 0.0, 0.0),
    };
    // At zero the style sends no epilarynx target. Approach that same
    // live narrowing continuously, even while Ring is automated.
    let ring_base = if epilarynx * a > 0.0 { (1.0 - a) as f32 } else { 0.0 };
    let p = SungPosture { larynx, pull: pull * a, root: root * a, epilarynx: epilarynx * a, ring_base, velum: NASAL_PORT * n };
    (p.pull > 0.0 || p.root != 0.0 || p.epilarynx > 0.0 || p.velum > 0.0).then_some(p)
}

/// A bend's blending strength against the note's own pitch (6): it wins while it lasts.
const BEND_STRENGTH: f64 = 30.0;

/// Pitch gestures for a syllable's bends on a vowel sung at `hz` from a to b.
fn bend_gestures(bends: &[Bend], hz: f64, a: f64, b: f64, out: &mut Vec<Gesture>) {
    let d = b - a;
    if d <= 0.02 {
        return;
    }
    for bend in bends {
        let len = js_min(bend.len * d, bend.max);
        let (t0, t1) = match bend.at {
            Edge::Start => (a - 0.03, a + len),
            Edge::Middle => ((a + b - len) / 2.0, (a + b + len) / 2.0),
            Edge::End => (b - len, b + 0.02),
        };
        let f = hz * crate::math::pow(2.0, bend.st / 12.0);
        out.push(Gesture::new(t0, t1, 0.015, 0.04, BEND_STRENGTH, Targets::default().with(ControlKey::F0, f)).label("bend"));
    }
}

fn melisma(s: &Syllable) -> bool {
    s.melisma == Some(true)
}

/// What a syllable's front end says the voice lags its onset's last consonant (s,
/// `Syllable::voice_lag`): the consonants are sung that much earlier, so the voice comes in where
/// the vowel is due and not an aspiration after it. Unsaid, or with no onset: none.
fn voice_lag(syl: &Syllable) -> f64 {
    if melisma(syl) || syl.onset.is_empty() { 0.0 } else { js_max(0.0, syl.voice_lag.unwrap_or(0.0)) }
}

/// How long before its beat a syllable's vowel starts (s): its voice lag. Not before a medial
/// glide: there the glide takes the lag at its own start (`medial_glide`), is voiced for as long
/// as before and ends on the beat. With the lag taken out of the glide instead, 快 kuai's
/// rounding was over before the voice began and the medial was lost (tests/medials.rs).
fn vowel_lead(syl: &Syllable) -> f64 {
    if onglide(&syl.nucleus.ipa).is_some() { 0.0 } else { voice_lag(syl) }
}

/// How long a rising nucleus's glide is sung in a song (s): its own time, and before it what the
/// voice lags the onset (the breathed start of 快 kuai's glide). A live note has no beat to be
/// ahead of and sings the glide's own time.
fn medial_glide(syl: &Syllable) -> f64 {
    MEDIAL_GLIDE + voice_lag(syl)
}

/// Apply the front end's alternative after rests and automatic breaths
/// have split the score. A tie or a hand-timed onset takes priority.
fn link_onsets(notes: &mut [SungNote], body: BodyMix, natural: f64) {
    for k in 1..notes.len() {
        let Some(mut alt) = notes[k].syl.linked_onset.take() else { continue };
        let prev = &notes[k - 1].syl;
        if prev.phrase_end || !prev.coda.is_empty() || !super::planner::is_vowel(&prev.nucleus.ipa, body) {
            continue;
        }
        let syl = &mut notes[k].syl;
        // (a lag that isn't the release's own was timed by hand)
        let hand_timed = syl.onset.len() != 1 || syl.onset[0].dur.is_some() || (alt.vot.is_some() && syl.voice_lag.is_some() && syl.voice_lag != syl.onset[0].vot);
        if melisma(syl) || hand_timed {
            continue;
        }
        // Place of contact is categorical. Ease the lag and aspiration
        // into the new articulation. On fast notes the fitting pass scales
        // both together, reserving 60% for the vowel at full depth.
        if let Some(short) = alt.vot {
            let long = syl.onset[0].vot.unwrap_or(short);
            alt.vot = Some(short + (1.0 - natural) * (long - short));
            syl.voice_lag = alt.vot;
            let share = 1.0 - 0.6 * natural;
            syl.onset_share = Some(syl.onset_share.map_or(share, |s| js_min(s, share)));
        }
        alt.abduction_scale = alt.abduction_scale.map(|scale| 1.0 - (1.0 - scale) * natural);
        let full = cdur(&syl.onset[0].ipa, body, 0.8);
        alt.dur = alt.dur.map(|short| short + (1.0 - natural) * (full - short));
        syl.onset[0] = *alt;
    }
}

/// The folds must be free for the next consonant, possibly before its
/// beat. Share this rule between the planner and separately queued songs.
pub(crate) fn fit_exhale(g: &mut Gesture, at: f64) -> bool {
    if g.end() <= at {
        return true;
    }
    if g.t0 >= at {
        return false;
    }
    // With less than a full closing ramp, part the folds less as well.
    // A full-strength opening that shuts in a fraction of a millisecond
    // would still cut a hole in the preceding vowel.
    let close = js_min(g.ramp_out, at - g.t0);
    g.strength *= close / g.ramp_out;
    g.t1 = at - close;
    g.ramp_out = close;
    true
}

/// Plan a whole melody: one utterance per phrase, so each phrase gets its own breath.
pub fn plan_song(notes: &[SungNote], o: &SongOptions) -> Plan {
    plan_song_after(notes, o, None)
}

/// A language may reserve a share of the preceding beat for a consonant.
/// Never refit the performer's timing, even when that share is exceeded.
fn automatic_share(syl: &Syllable) -> Option<f64> {
    syl.onset_share.filter(|s| *s > 0.0 && syl.onset.iter().all(|c| c.dur.is_none() && (c.vot.is_none() || c.vot == syl.voice_lag)))
}

/// Like [`plan_song`], with the previous note's beat in the same seconds
/// as `o.t0`. A short written rest can otherwise let an anticipated
/// consonant cover the entire vowel of a separately planned phrase.
pub fn plan_song_after(notes: &[SungNote], o: &SongOptions, previous_beat: Option<f64>) -> Plan {
    // with catch breaths, a long run without a phrase end breathes where a singer would
    // ([`auto_breath_points`]): the planner's own copy of the notes ends a phrase there
    let marked: Vec<SungNote>;
    let points = auto_breath_points(notes, o);
    let natural = unit(o.natural);
    let link = natural > 0.0 && notes.iter().any(|n| n.syl.linked_onset.is_some());
    let notes: &[SungNote] = if points.is_empty() && !link {
        notes
    } else {
        let mut m = notes.to_vec();
        for &k in &points {
            m[k].syl.phrase_end = true;
        }
        if link {
            link_onsets(&mut m, o.body, natural);
        }
        marked = m;
        &marked
    };
    let beat = 60.0 / o.bpm;
    let mut gestures: Vec<Gesture> = Vec::new();
    let mut segments: Vec<PlannedSegment> = Vec::new();
    let mut times: Vec<f64> = Vec::with_capacity(notes.len());
    let mut t = o.t0;
    for n in notes {
        times.push(t);
        t += n.beats * beat;
    }
    let mut end = t;
    // each note's position in the bar's beats, counted over the whole call
    let mut beat_pos: Vec<f64> = Vec::with_capacity(notes.len());
    let mut bp = o.bar_pos;
    for n in notes {
        beat_pos.push(bp);
        bp += n.beats;
    }
    // where each note's vowel starts: on its beat, or ahead of it by what the voice lags the onset
    let mut starts: Vec<f64> = notes.iter().zip(&times).map(|(n, t)| t - vowel_lead(&n.syl)).collect();
    let orn = song_ornaments(o);
    // a syllable's own bend at this edge of its note's vowel leaves no room for an ornament there
    let own_bend = |k: usize, edge: Edge| !melisma(&notes[k].syl) && notes[k].syl.pitch.iter().any(|b| b.at == edge);
    let (full, recovery) = breath_budget(o, t - o.t0);
    let short_catch = if t - o.t0 > full { LUNG_REACTION + AUTO_BREATH_MIN / recovery } else { 0.0 };
    let mut breath_end = f64::NEG_INFINITY;
    let mut carried_onset = None;
    let mut i = 0;
    while i < notes.len() {
        let mut j = i;
        while j < notes.len() - 1 && !notes[j].syl.phrase_end {
            j += 1;
        }
        let mut segs: Vec<Segment> = Vec::new();
        let mut vowel_spans: Vec<(usize, f64, f64)> = Vec::new();
        // where each note's sound begins (its onset's start) and its vowel and coda end
        let mut sound_spans: Vec<(f64, f64)> = Vec::new();
        // the phrase's shakuri (vowel start, vowel end, note Hz) and fall (the same)
        let mut shakuri: Option<(f64, f64, f64, f64)> = None;
        let mut fall: Option<(f64, f64, f64)> = None;
        // (note, vowel start, vowel end) of syllables with bends
        let mut bend_spans: Vec<(usize, f64, f64)> = Vec::new();
        // (vowel start, vowel end, fraction nasalised, the tongue body's approach to the coda) of
        // closing rhymes
        let mut closing_spans: Vec<(f64, f64, f64, Option<(f64, Targets)>)> = Vec::new();
        // a closing rhyme's nasal coda that ends the phrase: (its end, the closure it holds)
        let mut final_coda: Option<(f64, Targets)> = None;
        // each note's onset and coda consonants, at the note's pitch (a coda at the pitch of the
        // note whose syllable it ends; a melisma has neither)
        let hz_of = |k: usize| midi_to_hz(notes[k].midi);
        // a bend at the vowel's start begins in the onset: the consonants already sing its pitch, so
        // a rising tone starts low instead of starting at the note and dipping
        let onset_hz = |k: usize| {
            let start = notes[k].syl.pitch.iter().find(|b| b.at == Edge::Start).map_or(0.0, |b| b.st);
            hz_of(k) * crate::math::pow(2.0, start / 12.0)
        };
        let onset_for = |k: usize| {
            if melisma(&notes[k].syl) {
                return Vec::new();
            }
            let mut on = consonants_at(&notes[k].syl.onset, o.body, 0.8, onset_hz(k));
            // a rising nucleus's medial glide ends the onset, so it is done by the beat
            if let Some(a) = onglide(&notes[k].syl.nucleus.ipa) {
                on.push(nucleus_part(a, medial_glide(&notes[k].syl), onset_hz(k), &notes[k].syl.nucleus));
            }
            on
        };
        // Look ahead one onset. Fit it once and pass it to the next phrase.
        let mut onsets: Vec<_> = (i..(j + 2).min(notes.len())).map(|k| carried_onset.take().unwrap_or_else(|| onset_for(k))).collect();
        let mut codas: Vec<Vec<Segment>> = (i..=j)
            .map(|k| if k < j && melisma(&notes[k + 1].syl) { Vec::new() } else { consonants_at(&last_of_chain(notes, k).coda, o.body, 0.8, hz_of(k)) })
            .collect();
        // the phrase's last vowel leaves a short breath before the next phrase. The call's last
        // phrase is followed by a rest (callers split phrases at rests), so the breath comes from
        // the rest: hold that note to its end, less the breath's release.
        let reserve = if j == notes.len() - 1 { 0.05 } else { 0.12 };
        let mut last_end = times[j] + notes[j].beats * beat - js_min(reserve, 0.3 * notes[j].beats * beat);
        // a syllable that says so (`Syllable::onset_share`) shortens what comes before its vowel
        // to a share of the time since the vowel before: the coda there, its own consonants and
        // glide, and the voice's lag with its aspiration
        // A comma in a fast run need not leave time for a full breath.
        // A phrase-initial か used to close over almost the entire preceding
        // sixteenth. Honour the same share across the break, keeping its
        // phrase-initial articulation and any explicitly timed consonants.
        let fit_across = natural > 0.0 && notes.get(j + 1).and_then(|n| automatic_share(&n.syl)).is_some();
        for k in i..j + usize::from(fit_across) {
            let Some(share) = notes[k + 1].syl.onset_share.filter(|s| *s > 0.0) else { continue };
            let lead = times[k + 1] - starts[k + 1];
            let cons = total(&codas[k - i]) + total(&onsets[k + 1 - i]) + lead;
            let room = share * (times[k + 1] - times[k]);
            if cons > room && cons > 0.0 {
                let f = room / cons;
                for c in codas[k - i].iter_mut().chain(onsets[k + 1 - i].iter_mut()) {
                    c.dur = Some(js_max(MIN_CONSONANT, c.dur.unwrap_or(0.0) * f));
                    c.vot = c.vot.map(|v| v * f);
                }
                starts[k + 1] = times[k + 1] - lead * f;
            }
        }
        carried_onset = if j + 1 < notes.len() { onsets.pop() } else { None };
        let next_onset = carried_onset.as_ref().map(|onset| starts[j + 1] - total(onset));
        // the call's first phrase has only the time before its first beat, and the plan's time 0
        // is where a render starts. A syllable that leads the beat (`Syllable::voice_lag`)
        // shortens its consonants to fit, as it does on a fast note: sung 90 ms earlier, 窗
        // chuang's began 13 ms before time 0 from a beat at 0.3 s, and the start was cut
        if i == 0 {
            let lead = times[0] - starts[0];
            let cons = total(&onsets[0]) + lead;
            // After a written rest the previous beat bounds the pickup,
            // even inside the usual preparation time at the file's start.
            let room = if natural > 0.0 && let Some(prev) = previous_beat.filter(|p| *p >= 0.0 && *p < times[0])
                && let Some(share) = automatic_share(&notes[0].syl)
            {
                js_min(1.0, share) * (times[0] - prev)
            } else if voice_lag(&notes[0].syl) > 0.0 {
                times[0] - PHRASE_LEAD
            } else {
                cons
            };
            if cons > room && room > 0.0 {
                let f = room / cons;
                for c in onsets[0].iter_mut() {
                    c.dur = Some(js_max(MIN_CONSONANT, c.dur.unwrap_or(0.0) * f));
                    c.vot = c.vot.map(|v| v * f);
                }
                starts[0] = times[0] - lead * f;
            }
        }
        // a catch breath: the phrase's last sound ends early enough that the breath is off for the
        // gap before the next phrase's breath comes in (its onset stays where it is). Everything
        // that ends with the phrase (the coda, the folds' let-go, the breath's knots, a fall's
        // hold, a held nasal, the register) follows `last_end`.
        if let Some(at) = next_onset.filter(|_| o.catch_breath > 0.0) {
            let want = js_min(1.0, o.catch_breath) * CATCH_BREATH_GAP;
            let gap = at - BREATH_RAMP_IN - (last_end + SUNG_BREATH_TAIL);
            let vowel = last_end - starts[j] - total(&codas[j - i]);
            if gap < want && vowel >= CATCH_BREATH_MIN_VOWEL {
                // (what the next phrase's voice lags its onset is this note's to give, as inside a phrase: taken
                // from the breath, a phrase that starts with か had 50 ms less of one)
                last_end -= js_min(want - gap, CATCH_BREATH_SHARE * vowel + voice_lag(&notes[j + 1].syl));
            }
        }
        // A short vowel can leave too little room for a catch breath.
        // End at the next closure even if no further shortening was needed.
        if let Some(at) = next_onset.filter(|_| fit_across) {
            last_end = js_min(last_end, at);
        }
        // how long past the phrase's end its last sound may be held while the voice fades (a nasal
        // coda's closure): until the voice is gone, but when another phrase
        // follows in this call, only until 50 ms (the hold's release) before that phrase's first
        // consonant, so the hold is out of its way
        let fade = next_onset.map_or(0.15, |at| js_min(0.15, js_max(0.0, at - 0.05 - last_end)));
        for k in i..=j {
            let (span, next) = if k < j { (starts[k + 1] - starts[k], &mut onsets[k + 1 - i][..]) } else { (last_end - starts[k], &mut [][..]) };
            fit([&mut codas[k - i][..], next], span);
        }
        let first_onset = total(&onsets[0]);
        for k in i..=j {
            let n = &notes[k];
            let hz = hz_of(k);
            let next_melisma = k < j && melisma(&notes[k + 1].syl);
            let mut coda = std::mem::take(&mut codas[k - i]);
            let mut onset = std::mem::take(&mut onsets[k - i]);
            // vowel from this note's beat to the next note's onset (less this note's coda)
            let note_end = if k < j { starts[k + 1] - total(&onsets[k + 1 - i]) } else { last_end };
            // only consonants squeezed to their floor can leave less than MIN_VOWEL
            let vdur = js_max(0.02, note_end - starts[k] - total(&coda));
            // the phrase's first vowel slides up from below (its onset already sings the low pitch,
            // as a bend at the start does), its last falls away (its coda stays down)
            if k == i && orn.shakuri > 0.0 && vdur >= SHAKURI_MIN_SPAN && !melisma(&n.syl) && !own_bend(k, Edge::Start) {
                let low = hz * crate::math::pow(2.0, -SHAKURI_ST * orn.shakuri / 12.0);
                for c in onset.iter_mut() {
                    c.f0 = Some(low);
                }
                shakuri = Some((starts[k] - total(&onset), starts[k], starts[k] + vdur, hz));
            }
            if k == j && orn.fall > 0.0 && vdur >= FALL_MIN_SPAN && !own_bend(k, Edge::End) {
                let low = hz * crate::math::pow(2.0, -FALL_ST * orn.fall / 12.0);
                for c in coda.iter_mut() {
                    c.f0 = Some(low);
                }
                fall = Some((starts[k], starts[k] + vdur, hz));
            }
            let sound_from = starts[k] - total(&onset);
            segs.extend(onset);
            // the nucleus in time: the vowel that holds from the beat (a rising nucleus's glide
            // came with the onset), and a falling off-glide over the held part's last share (not
            // when a melisma continues the vowel)
            let nuc = n.syl.nucleus.ipa.as_str();
            let rest = vdur;
            // A continuing tie has neither off-glide nor coda. Only the
            // last note needs its parent's closing-rhyme instructions.
            let closing = if next_melisma { None } else { last_of_chain(notes, k).closing.filter(|c| *c > 0.0) };
            match (offglide(nuc).filter(|_| !next_melisma), closing) {
                // a closing rhyme: the vowel moves into the off-glide over the note's end and the
                // glide is not held (half the movement is the glide coming in, half the vowel letting go)
                (Some(b), Some(c)) => {
                    let half = 0.5 * js_min(c, CLOSING_SHARE * rest);
                    segs.push(nucleus_part(held_vowel(nuc), rest - half, hz, &n.syl.nucleus));
                    segs.push(Segment { glide: Some(half), ..nucleus_part(b, half, hz, &n.syl.nucleus) });
                }
                (Some(b), None) => {
                    let share = js_min(0.95, js_max(0.05, last_of_chain(notes, k).offglide_share.unwrap_or(OFFGLIDE)));
                    segs.push(nucleus_part(held_vowel(nuc), rest * (1.0 - share), hz, &n.syl.nucleus));
                    segs.push(nucleus_part(b, rest * share, hz, &n.syl.nucleus));
                }
                (None, _) => segs.push(nucleus_part(held_vowel(nuc), rest, hz, &n.syl.nucleus)),
            }
            if coda.first().is_some_and(|c| matches!(c.ipa.as_str(), "m" | "n" | "ŋ")) {
                // the syllable whose coda this is decides (a melisma's coda is its parent's)
                let lead = last_of_chain(notes, k).nasal_lead.unwrap_or(0.0);
                if closing.is_some() {
                    closing_spans.push((starts[k], starts[k] + vdur, lead, coda_approach(&coda[0].ipa, held_vowel(nuc), o.body, o.openness)));
                    if k == j && coda.len() == 1 {
                        final_coda = closure(&coda[0].ipa, o.body).map(|t| (starts[k] + vdur + total(&coda), t));
                    }
                }
            }
            sound_spans.push((sound_from, starts[k] + vdur + total(&coda)));
            segs.extend(coda);
            vowel_spans.push((k, starts[k], starts[k] + vdur));
            // bends shape their syllable's first note (a melisma continues at the written pitches)
            if !n.syl.pitch.is_empty() && !melisma(&n.syl) {
                bend_spans.push((k, starts[k], starts[k] + vdur));
            }
        }
        if !segs.is_empty() {
            // the planner lays segments out from t0 + 0.06: start so the first vowel lands on its beat
            let mut plan = plan_utterance(&segs, &PlanOptions { body: o.body, t0: starts[i] - first_onset - 0.06, f0: Some(hz_of(i)), intonation: Some(Intonation::Flat), sung: Some(true), openness: (o.openness > 0.0).then_some(o.openness), posture: style_posture(&o.style, o.posture.unwrap_or(1.0), o.nasal), pitch_adapt: pitch_adapt(o.pitch_adapt, o.body, &o.style), ..Default::default() });
            if let Some(at) = next_onset {
                // Let the folds part only when they can open and close before the next sound.
                // The next phrase's first consonant or medial glide can start before its beat.
                plan.gestures.retain_mut(|g| g.label_str() != EXHALE_LABEL || fit_exhale(g, at));
            }
            if short_catch > 0.0 && let Some(b) = plan.gestures.iter_mut().find(|g| g.label_str() == "breath") {
                // A quick catch before /k/ can be too short even for the
                // shortest automatic phrase. Build pressure during the silent
                // closure. Keep its release and every vowel on the same beat.
                let gap = b.t0 - b.ramp_in - breath_end;
                if gap > LUNG_REACTION && gap < short_catch
                    && let Some(p) = phoneme(&segs[0].ipa, o.body)
                    && p.manner == Manner::Stop && p.voicing == Voicing::Voiceless
                {
                    // Never start the ramp after closure begins. Leave at
                    // least 20 ms at full drive before the release.
                    let room = js_max(0.0, segs[0].dur.unwrap_or(0.0) - 0.020);
                    b.t0 += natural * js_min(short_catch - gap, js_min(room, b.ramp_in));
                }
                breath_end = b.end();
            }
            if o.support > 0.0 || (o.accent > 0.0 && o.meter > 0.0) {
                support_breath(&mut plan.gestures, &notes[i..=j], &starts[i..=j], &beat_pos[i..=j], o);
            }
            if o.natural > 0.0 {
                coordinate_legato(&mut plan, notes, &vowel_spans, &sound_spans, natural);
                release_before_unrounded_u(&mut plan, natural);
            }
            gestures.extend(plan.gestures);
            segments.extend(plan.segments);
            for &(k, a, b) in &bend_spans {
                bend_gestures(&notes[k].syl.pitch, hz_of(k), a, b, &mut gestures);
            }
            // a closing rhyme's nasal coda: the velum comes down gradually over the nasalised part of
            // the vowel (strength 2 follows the ramp itself, see Articulators) instead of dropping
            // at its start, and the tongue body is on its way to a velar coda before it closes
            for (a, b, lead, approach) in closing_spans {
                let len = js_min(lead * (b - a), 0.25);
                if len > 0.0 {
                    // open before the coda's closure starts (~55 ms ahead of b): a close vowel that
                    // closed first was a stop for a moment (东 dong dipped 9 dB before its -ng)
                    gestures.push(Gesture::new(b - 0.06, b + 0.02, len, 0.03, 2.0, Targets::default().with(ArticKey::Velum, 0.3)).label("nasal vowel"));
                }
                if let Some((pull, t)) = approach {
                    let len = js_min(CLOSING_APPROACH_MAX, 0.5 * (b - a));
                    gestures.push(Gesture::new(b - 0.01, b + 0.02, len, 0.03, pull, t).label("coda approach"));
                }
            }
            // and at the end of a phrase it stays closed, the velum open, until the voice has faded:
            // the closure used to let go as the breath stopped, a short vowel after the nasal
            // (安 an ended [an-ə], a 3.5 dB bump)
            if let Some((t, hold)) = final_coda {
                // (the velum stays down past the tongue's release, so no pressure is left to pop. The
                // release itself still measures -29 dB re the vowel, 0.2 s after the voice ends.)
                // Before another phrase the hold is only as long as `fade` and lets go quickly.
                let alone = j + 1 >= notes.len();
                let (held, release, velum) = if alone { (0.1, 0.12, 0.25) } else { (js_min(0.1, fade), 0.05, js_min(0.1, fade)) };
                gestures.push(Gesture::new(t - 0.03, t + held, 0.02, release, 40.0, hold).label("coda held"));
                gestures.push(Gesture::new(t - 0.03, t + velum, 0.02, 0.05, 4.0, Targets::default().with(ArticKey::Velum, 0.45)).label("velum"));
            }
            let room = ornament_gestures(notes, &vowel_spans, j, &orn, shakuri, fall, next_onset, &own_bend, &mut gestures);
            if o.natural > 0.0 {
                pitch_transitions(notes, &vowel_spans, &sound_spans, &room, o, &mut gestures);
            }
            // the register, note by note: each holds from where its sound begins to where the next
            // one's does (the last to the end of its coda), so legato notes cross-fade without a dip
            if unit(o.register) > 0.0 {
                let p = passaggio(o.body, &o.style);
                let mut prev = None;
                for (n, k) in (i..=j).enumerate() {
                    let r = head_ness(o.register, notes[k].midi, p, prev);
                    prev = Some(r);
                    let a = sound_spans[n].0;
                    let b = if k < j { sound_spans[n + 1].0 } else { sound_spans[n].1 };
                    if r > 0.0 {
                        gestures.push(register_gesture(a, b, r));
                    }
                }
            }
            let vstyle = shaped_vibrato_style(&o.style, o.vibrato_shape);
            let x = unit(o.vibrato_shape);
            let mut spans = vowel_spans.iter().copied().peekable();
            while let Some((k, a, mut b)) = spans.next() {
                // A written continuation at the same pitch (e.g. あー) sustains one
                // vowel. Don't restart the bloom, or lose it on two short notes.
                // A kobushi or fall still ends the course on its own note.
                let mut last = k;
                if vstyle != VibratoStyle::PLAIN {
                    while let Some(&(next, _, end)) = spans.peek() {
                        if !melisma(&notes[next].syl) || notes[next].midi != notes[k].midi || room.cut.iter().any(|(n, _)| *n == last) {
                            break;
                        }
                        last = next;
                        b = end;
                        spans.next();
                    }
                }
                if b - a > 0.3 {
                    let (dv, dd) = if x > 0.0 { note_variety(k, notes[k].midi) } else { (0.0, 0.0) };
                    // Budget time for a stable attack and several oscillations.
                    // A passing syllable should not shake as much as a held one.
                    let cycles = (b - a) * 6.0 * vstyle.rate;
                    let bloom = 1.0 - unit(o.natural) * x * (1.0 - smoothstep(1.8, 4.5 + 0.6 * dv, cycles));
                    let course = VibratoCourse {
                        style: vstyle,
                        delay: 1.0 + VIBRATO_VARIETY * x * dv,
                        depth: bloom * (1.0 + VIBRATO_VARIETY * x * dd),
                        cut: room.cut.iter().find(|(n, _)| *n == last).map(|(_, t)| *t),
                        not_before: room.slid.filter(|(n, _)| *n == k).map_or(f64::NEG_INFINITY, |(_, t)| t),
                    };
                    push_sung_vibrato(a, b, o.vibrato, orn.vibrato_late, &course, &mut gestures);
                }
            }
            end = js_max(end, plan.end);
        }
        i = j + 1;
    }
    Plan { gestures, segments, end }
}

/// Join the two scored pitches in a single crossfade. A short symmetric
/// command plus the voice's 30 ms glide rushed the start and delayed
/// the finish. Start the change early, then let the correction in
/// `pitch_transitions` take it through the last part of the interval.
/// An onset consonant already supplies part of that lead.
/// Between adjacent vowels the tongue and lips need about 25 ms to move
/// after the command. Anticipate that lag without moving the beat, any
/// consonant, lexical pitch curve or phrase boundary.
fn coordinate_legato(plan: &mut Plan, notes: &[SungNote], vowels: &[(usize, f64, f64)], sounds: &[(f64, f64)], natural: f64) {
    let join = |at: f64, pitch: bool| {
        let n = sounds.partition_point(|&(t, _)| t < at - 1e-6);
        if n == 0 || n == sounds.len() || (sounds[n].0 - at).abs() > 1e-6 {
            return None;
        }
        let (prev, a, b) = vowels[n - 1];
        let (next, c, d) = vowels[n];
        if (b - at).abs() > 1e-6 || !notes[prev].syl.pitch.is_empty() || !notes[next].syl.pitch.is_empty() {
            return None;
        }
        let amount = natural * smoothstep(0.12, 0.24, js_min(b - a, d - c));
        if !pitch {
            return ((c - at).abs() < 1e-6).then_some((amount, 0.026, 0.0));
        }
        let lead = 0.040 - clamp(c - at, 0.0, 0.025);
        // Across an uninterrupted vowel, give tension time to build
        // before the change. Keep short consonant targets intact.
        let width = if (c - at).abs() >= 1e-6 {
            0.030
        } else if notes[next].midi > notes[prev].midi {
            0.112
        } else {
            0.078
        };
        (notes[prev].midi != notes[next].midi).then_some((amount, lead, width))
    };
    // The planner emits vowel and consonant pitches in separate passes.
    // Find each side by time, independent of gesture order.
    for g in &mut plan.gestures {
        if let Some(x) = g.targets.get(ArticKey::TtX) && g.label_str() == "ɕ" {
            // The raised i distinguishes sung し from しゃ and other languages' /ɕi/.
            // On very short notes the minimum segment lengths can delay the
            // vowel, so follow the actual release rather than the nominal beat.
            let n = plan.segments.partition_point(|s| s.t0 < g.t1 - 1e-6);
            if plan.segments.get(n).is_some_and(|s| (s.t0 - g.t1).abs() < 1e-6 && s.ipa == "i\u{31d}")
                && let Some(y) = g.targets.get(ArticKey::TtY)
            {
                // Follow the palate forward (template cm). The constriction
                // was nearly 3 cm behind the teeth, driving the same wall source
                // as ひ. Lower the tip with the slope to preserve its calibrated
                // gap. Moving forward alone would turn the fricative into a stop.
                g.targets.set(ArticKey::TtX, x + 0.45 * natural).set(ArticKey::TtY, y - 0.41 * natural);
            }
        }
        let pitch = g.targets.has(ControlKey::F0);
        let vowel = g.targets.has(ArticKey::TbX) && g.targets.has(ArticKey::LipAp) && g.targets.has(ArticKey::Jaw);
        if !pitch && !vowel {
            continue;
        }
        if let Some((amount, lead, width)) = join(g.t0, pitch) {
            g.t0 -= amount * (lead - 0.5 * width);
            if pitch {
                g.ramp_in += amount * (width - g.ramp_in);
            }
        }
        if let Some((amount, lead, width)) = join(g.t1, pitch) {
            g.t1 = js_max(g.t0, g.t1 - amount * (lead + 0.5 * width));
            if pitch {
                g.ramp_out += amount * (width - g.ramp_out);
            }
        }
    }
}

/// A sung /ɯ/ borrows some of /u/'s rounding. Delay that movement until
/// after alveolar frication (つ, ず, す). Protruding the lips early lengthens
/// the cavity in front of the constriction and darkens the hiss. Leave the
/// palatal ちゅ and じゅ, the closure and the vowel's timing alone.
fn release_before_unrounded_u(plan: &mut Plan, natural: f64) {
    for pair in plan.segments.windows(2) {
        let (c, v) = (&pair[0], &pair[1]);
        if !v.ipa.starts_with('ɯ') || !matches!(c.ipa.as_str(), "ts" | "dz" | "s" | "z") {
            continue;
        }
        let lips = Targets::default().with(ArticKey::LipProt, 0.0).with(ArticKey::LipWidth, 1.0);
        plan.gestures.push(Gesture::new(c.t0, c.t1, 0.025, 0.025, 4.0 * natural, lips).label("unround"));
    }
}

/// Preparation and overshoot on connected notes. Saitou et al. (Interspeech
/// 2009, table 1) measured about 10% of the interval for 120 ms on either side
/// of the change in one tenor. Use that as a scale, with less on short notes,
/// ensemble singing and wide leaps. The voice's 30 ms glide smooths both.
fn pitch_transitions(notes: &[SungNote], vowels: &[(usize, f64, f64)], sounds: &[(f64, f64)], room: &OrnamentRoom, o: &SongOptions, out: &mut Vec<Gesture>) {
    let amount = unit(o.natural) * match o.style.as_str() {
        "choral" | "sacred" => 0.45,
        "classical" | "opera" => 0.75,
        _ => 1.0,
    };
    let mut bump = |k: usize, t: f64, st: f64, rise: f64, fall: f64| {
        let f = blend_target(midi_to_hz(notes[k].midi), amount * st, NOTE_PITCH_STRENGTH);
        out.push(Gesture::new(t, t, rise, fall, NOTE_PITCH_STRENGTH, Targets::default().with(ControlKey::F0, f)).label("intonation"));
    };
    for (n, &(k, a, b)) in vowels.iter().enumerate() {
        // Leave the front end's lexical bends and the singer's turns intact.
        if !notes[k].syl.pitch.is_empty() || room.cut.iter().any(|&(i, _)| i == k) || room.slid.is_some_and(|(i, _)| i == k) {
            continue;
        }
        if n == 0 {
            if b - a > 0.22 {
                // Tension is set before the first sound and corrected in
                // the first tenth of a second. The rise in air pressure
                // already pulls the onset low. Let preparation err either
                // way (76 of 194 straight VocalSet attacks started high).
                let take = o.body.traits.clamped().take as usize;
                // A lighter register reaches tension sooner. Keep the
                // motor variation independent of the pitch class so
                // transposing one semitone cannot invert a whole attack.
                let head = head_ness(o.register, notes[k].midi, passaggio(o.body, &o.style), None);
                let phase = (k + take) as f64 * 0.618_034;
                let reach = phase - (phase + 0.5).floor();
                let vowel = held_vowel(&notes[k].syl.nucleus.ipa);
                let bias = super::planner::vowel_pitch_bias(vowel, o.body);
                let approach = clamp(1.10 * reach + 0.80 * head - 0.08 + bias, -0.70, 0.70);
                bump(k, a, approach, ENTRY_INTONATION.0, ENTRY_INTONATION.1);
            }
            continue;
        }
        let (prev, start, end) = vowels[n - 1];
        let step = (notes[k].midi - notes[prev].midi).clamp(-4.0, 4.0);
        if step == 0.0 || !notes[prev].syl.pitch.is_empty() || room.cut.iter().any(|&(i, _)| i == prev) {
            continue;
        }
        let change = sounds[n].0;
        let joined = (change - end).abs() < 1e-6 && (a - change).abs() < 1e-6;
        let scale = smoothstep(0.12, if joined { 0.30 } else { 0.34 }, js_min(end - start, b - a));
        if scale == 0.0 {
            continue;
        }
        // The pitch starts moving during the consonant, not at the vowel.
        // End the preparation before the two pitch gestures crossfade.
        if end - start >= 0.28 && change - end < 0.04 && room.slid.is_none_or(|(i, t)| i != prev || t < change - 0.18) {
            if joined {
                bump(prev, change - 0.110, -0.02 * step * scale, 0.070, 0.050);
            } else {
                bump(prev, change - 0.090, -0.098 * step * scale, 0.080, 0.045);
            }
        }
        if joined {
            // On a continuous vowel the folds approach the next note
            // slowly, then pass it and settle. Upward steps overshoot
            // more than downward ones in VocalSet's straight scales.
            let (base, slope) = if step > 0.0 { (0.53, 0.09) } else { (0.37, 0.045) };
            let overshoot = slope * step + base * clamp(step, -1.0, 1.0);
            bump(k, change + 0.006, overshoot * scale, 0.039, 0.070);
        } else {
            bump(k, change + 0.062, 0.11 * step * scale, 0.060, 0.075);
        }
    }
}

/// A phrase's pitch ornaments (see [`style_ornaments`]): its kobushi, on the longest vowel (the
/// later of equals) at least [`KOBUSHI_MIN_SPAN`] long that another note of the phrase follows and
/// whose syllable has no bend of its own at the end; the shakuri and fall `plan_song` chose (vowel
/// start, vowel end, note Hz; the shakuri's first the start of the onset). `j` is the phrase's last note.
/// Returns where the vibrato must make room ([`OrnamentRoom`]).
#[allow(clippy::too_many_arguments)]
fn ornament_gestures(notes: &[SungNote], spans: &[(usize, f64, f64)], j: usize, orn: &Ornaments, shakuri: Option<(f64, f64, f64, f64)>, fall: Option<(f64, f64, f64)>, next_onset: Option<f64>, own_bend: &dyn Fn(usize, Edge) -> bool, out: &mut Vec<Gesture>) -> OrnamentRoom {
    let mut room = OrnamentRoom::default();
    if orn.kobushi > 0.0 {
        let mut best: Option<(usize, f64, f64)> = None;
        for &(k, a, b) in spans {
            if k < j && b - a >= KOBUSHI_MIN_SPAN && !own_bend(k, Edge::End) && best.is_none_or(|(_, x, y)| b - a >= y - x) {
                best = Some((k, a, b));
            }
        }
        if let Some((k, a, b)) = best {
            let hz = midi_to_hz(notes[k].midi);
            // up and back before a note at the same pitch or lower, down and back before a higher one
            let dir = if notes[k + 1].midi > notes[k].midi { -1.0 } else { 1.0 };
            let len = js_min(KOBUSHI_LEN, KOBUSHI_SHARE * (b - a));
            let mid = b - KOBUSHI_END - KOBUSHI_GLIDE_LEAD - 0.5 * len;
            let f = blend_target(hz, dir * KOBUSHI_ST * orn.kobushi / KOBUSHI_GLIDE_GAIN, ORNAMENT_STRENGTH);
            // t0 = t1: one raised-cosine bump over `len`
            out.push(Gesture::new(mid, mid, 0.5 * len, 0.5 * len, ORNAMENT_STRENGTH, Targets::default().with(ControlKey::F0, f)).label("kobushi"));
            room.cut.push((k, mid - 0.5 * len));
        }
    }
    if let Some((onset, a, b, hz)) = shakuri {
        let len = js_min(SHAKURI_LEN, SHAKURI_SHARE * (b - a));
        let st = -SHAKURI_ST * orn.shakuri;
        // held low from before the phrase's first sound (its onset consonants are already low; a
        // bend at the start begins 0.03 s early, and here the voice has to get there from wherever
        // it was), as strong as a bend, at the low pitch itself so the onset sits there...
        let low = hz * crate::math::pow(2.0, st / 12.0);
        out.push(Gesture::new(onset - SHAKURI_LEAD, a, 0.015, 0.02, HOLD_STRENGTH, Targets::default().with(ControlKey::F0, low)).label("shakuri"));
        // ...then the slide from the vowel's start, against the vowel's own pitch: it comes in as
        // that does (`pitch_ramp`), so the two keep their mean at the low pitch, and lets go over `len`
        let r = js_min(0.06, js_max(0.008, 0.5 * (b - a)));
        out.push(Gesture::new(a, a, r, len, ORNAMENT_STRENGTH, Targets::default().with(ControlKey::F0, blend_target(hz, st, ORNAMENT_STRENGTH))).label("shakuri"));
        // the phrase's first vowel is the shakuri's
        if let Some(&(k, ..)) = spans.first() {
            room.slid = Some((k, a + len));
        }
    }
    if let Some((a, b, hz)) = fall {
        let len = js_min(FALL_LEN, FALL_SHARE * (b - a));
        let st = -FALL_ST * orn.fall;
        // the drop, against the vowel's own pitch, letting go as that does (`pitch_ramp`)
        let r = js_min(0.06, js_max(0.008, 0.5 * (b - a)));
        out.push(Gesture::new(b, b, len, r, ORNAMENT_STRENGTH, Targets::default().with(ControlKey::F0, blend_target(hz, st, ORNAMENT_STRENGTH))).label("fall"));
        // held down through the release, but out of the way of the next phrase in this call
        let hold = next_onset.map_or(FALL_HOLD, |at| js_min(FALL_HOLD, js_max(0.0, at - 0.06 - b)));
        let low = hz * crate::math::pow(2.0, st / 12.0);
        out.push(Gesture::new(b, b + hold, 0.03, 0.05, HOLD_STRENGTH, Targets::default().with(ControlKey::F0, low)).label("fall"));
        if let Some(&(k, ..)) = spans.last() {
            room.cut.push((k, b - len));
        }
    }
    room
}

/// Where a phrase's ornaments leave the vibrato room: `cut`, (note, time) where a kobushi turn or a
/// fall's drop begins; `slid`, (note, time) where the shakuri's slide has arrived.
#[derive(Default)]
struct OrnamentRoom {
    cut: SmallVec<[(usize, f64); 2]>,
    slid: Option<(usize, f64)>,
}

/// The depth of the phrase arch is full at this phrase length (s); a shorter phrase gets less.
const SUPPORT_FULL_PHRASE: f64 = 2.0;
/// Interior knots of a support curve are at most this far apart (s).
const SUPPORT_KNOT_MAX: f64 = 0.25;
/// ... and a knot closer than this to its neighbour is dropped (s).
const SUPPORT_KNOT_MIN: f64 = 0.06;
/// Where the arch peaks, as a fraction of the phrase.
const SUPPORT_APEX: f64 = 0.6;
/// Pressure below the flat breath at the start of the phrase.
const SUPPORT_ONSET: f64 = 0.06;
/// Pressure above the flat breath at the apex.
const SUPPORT_LIFT: f64 = 0.08;
/// Pressure below the flat breath at the end, as the breath runs out.
const SUPPORT_RELEASE: f64 = 0.14;
/// Pressure per semitone above the phrase's mean pitch, and the most the pitch term moves it by.
const SUPPORT_PITCH: (f64, f64) = (0.012, 0.10);
/// ... in a woman. Up an octave of a slow scale nine women get 14 (soft) and 17 dB (loud) louder, eleven men 9 and
/// 10.5 (VocalSet). With the man's numbers she got 10 and he 11.5.
const SUPPORT_PITCH_FEMALE: (f64, f64) = (0.04, 0.28);

/// Metrical accent at accent 1: the pressure a strong beat's vowel starts with, above the flat breath.
/// About +1.2 dB: the voice gains about 1 dB per 10 % of pressure, measured on a held /ɑ/ with the
/// limiter out of the way. A first guess, to be tuned by listening; the amount is a per-style
/// setting (light for legato choral singing, more for popular styles).
const SUPPORT_ACCENT: f64 = 0.12;
/// A note on the middle of an even bar (beat 3 of 4/4) takes this share of the accent.
const SUPPORT_ACCENT_MEDIUM: f64 = 0.5;
/// The accent already holds this long before a vowel start (s), so the knot of a phrase-initial vowel
/// that starts just after the breath's own start carries it.
const SUPPORT_ACCENT_LEAD: f64 = 0.06;
/// ... and dies away over this long after it, as a half cosine (s).
const SUPPORT_ACCENT_DECAY: f64 = 0.25;

/// A short syllable has little room for a swell of its own. Group runs
/// with a little more breath at a melodic peak or stressed attack and
/// less on a passing subdivision. A pickup keeps its actual bar position.
/// Use neighbours within this phrase only. The pressure knots provide
/// the crossfade, without retiming consonants or retriggering a tie.
fn short_accent(notes: &[SungNote], k: usize, beat: f64, accent: f64) -> f64 {
    let note = &notes[k];
    let contour = if k > 0 && k + 1 < notes.len() {
        let neighbours = (notes[k - 1].midi + notes[k + 1].midi) * 0.5;
        clamp((note.midi - neighbours) / 3.0, -1.0, 1.0)
    } else {
        0.0
    };
    let stress = match note.syl.nucleus.stress {
        Some(1) => 1.0,
        Some(0) => -0.5,
        _ => 0.0,
    };
    let pulse = if accent > 0.0 { accent * cos(2.0 * PI * beat) } else { 0.0 };
    clamp(0.09 * pulse + 0.055 * contour + 0.05 * stress, -0.10, 0.10)
}

/// Replace a phrase's flat breath gesture with a chain of knots that crossfade into each other: the
/// blended BREATH is a cosine interpolation between the knots' values and the weight stays the
/// original's, so the onset and the release keep their timing. The values are the phrase arch
/// (rise to a peak, fall off at the end) plus a term that follows pitch, after the "phrase arch" and
/// "high loud" performance rules of the KTH rule system (Friberg, Sundberg). The numbers are first
/// guesses, to be tuned by listening. `starts` are the vowel starts of `notes` and `beat_pos` their
/// positions in the bar's beats (see `SongOptions::bar_pos`); the strong beats add a short accent bump.
fn support_breath(gestures: &mut Vec<Gesture>, notes: &[SungNote], starts: &[f64], beat_pos: &[f64], o: &SongOptions) {
    let Some(at) = gestures.iter().position(|g| g.label_str() == "breath" && g.targets.get(ControlKey::BREATH).is_some()) else { return };
    let b = gestures[at];
    let (t_first, t_last) = (b.t0, b.t1);
    if t_last - t_first < SUPPORT_KNOT_MIN {
        return;
    }
    // candidate times: the vowel starts, with extra knots in the gaps that are too long
    let mut cand: Vec<f64> = vec![t_first];
    let mut prev = t_first;
    for &s in starts.iter().filter(|&&s| s > t_first && s < t_last).chain(std::iter::once(&t_last)) {
        let n = ((s - prev) / SUPPORT_KNOT_MAX).ceil() as usize;
        for m in 1..n {
            cand.push(prev + (s - prev) * m as f64 / n as f64);
        }
        cand.push(s);
        prev = s;
    }
    let mut ts: Vec<f64> = vec![t_first];
    for &t in &cand[1..cand.len() - 1] {
        if t - ts[ts.len() - 1] >= SUPPORT_KNOT_MIN && t_last - t >= SUPPORT_KNOT_MIN {
            ts.push(t);
        }
    }
    ts.push(t_last);
    let span = t_last - t_first;
    // (a NaN setting counts as 0: it fails `> 0.0`)
    let s = if o.support > 0.0 { clamp(o.support, 0.0, 1.0) } else { 0.0 };
    let a = if o.meter > 0.0 && o.accent > 0.0 { clamp(o.accent, 0.0, 1.0) } else { 0.0 };
    // a note's metrical weight: 1 on the bar line, SUPPORT_ACCENT_MEDIUM on the middle of an even bar
    let weight = |b: f64| {
        let p = b.rem_euclid(o.meter);
        if p < 1e-6 || o.meter - p < 1e-6 {
            1.0
        } else if o.meter >= 4.0 && o.meter % 2.0 == 0.0 && (p - o.meter / 2.0).abs() < 1e-6 {
            SUPPORT_ACCENT_MEDIUM
        } else {
            0.0
        }
    };
    let weights: Vec<f64> = if a > 0.0 { beat_pos.iter().map(|&b| weight(b)).collect() } else { Vec::new() };
    let bump = |dt: f64| {
        if (-SUPPORT_ACCENT_LEAD..=0.0).contains(&dt) {
            1.0
        } else if dt > 0.0 && dt < SUPPORT_ACCENT_DECAY {
            0.5 + 0.5 * cos(PI * dt / SUPPORT_ACCENT_DECAY)
        } else {
            0.0
        }
    };
    // Only a local window can accent this knot. Use bump's own subtraction
    // at the cutoffs; a hand-timed onset may be out of order.
    let ordered = weights.len() > 32 && starts.is_sorted();
    let accent_at = |t: f64| {
        let mut range = 0..weights.len();
        if ordered {
            range.start = starts.partition_point(|&st| t - st >= SUPPORT_ACCENT_DECAY);
            range.end = starts.partition_point(|&st| t - st >= -SUPPORT_ACCENT_LEAD);
        }
        range.fold(0.0f64, |m, k| m.max(weights[k] * bump(t - starts[k])))
    };
    let depth = (span / SUPPORT_FULL_PHRASE).clamp(0.0, 1.0);
    let smooth = |x: f64| 0.5 - 0.5 * cos(PI * x);
    let arc = |u: f64| {
        if u <= SUPPORT_APEX {
            -SUPPORT_ONSET + (SUPPORT_LIFT + SUPPORT_ONSET) * smooth(u / SUPPORT_APEX)
        } else {
            SUPPORT_LIFT - (SUPPORT_LIFT + SUPPORT_RELEASE) * smooth((u - SUPPORT_APEX) / (1.0 - SUPPORT_APEX))
        }
    };
    let (mut weighted, mut beats) = (0.0, 0.0);
    for n in notes {
        weighted += n.midi * n.beats;
        beats += n.beats;
    }
    let mean_midi = if beats > 0.0 { weighted / beats } else { notes[0].midi };
    let natural = unit(o.natural);
    let her = natural * clamp(o.body.female, 0.0, 1.0);
    let per_semitone = SUPPORT_PITCH.0 + her * (SUPPORT_PITCH_FEMALE.0 - SUPPORT_PITCH.0);
    let pitch_max = SUPPORT_PITCH.1 + her * (SUPPORT_PITCH_FEMALE.1 - SUPPORT_PITCH.1);
    // At the end of a sustained vowel the phrase and syllable were
    // both tapering while the folds parted. The last 17 dB took
    // ~140 ms instead of 45–75 ms in the isolated long tones. Carry
    // some pressure into the release, then part the folds later.
    // Keep the end of the breath, including the next catch, fixed.
    let mut carry = 0.0;
    if s * natural > 0.0 {
        let k = notes.iter().rposition(|n| !melisma(&n.syl)).unwrap_or(0);
        let syl = &notes[k].syl;
        if syl.coda.is_empty() && super::planner::is_vowel(&syl.nucleus.ipa, o.body) {
            if let Some(g) = gestures.iter_mut().find(|g| g.label_str() == EXHALE_LABEL && g.ramp_in > 0.10) {
                carry = s * natural * smoothstep(0.40, 0.90, t_last - starts[k]);
                g.ramp_in *= 1.0 - 0.40 * carry;
            }
        }
    }
    let last = ts.len() - 1;
    let (mut first, mut next) = (0, 0);
    let knots: Vec<Gesture> = (0..=last)
        .map(|i| {
            let t = ts[i];
            let k = starts.partition_point(|&at| at <= t).saturating_sub(1);
            let pitch = (per_semitone * (notes[k].midi - mean_midi)).clamp(-pitch_max, pitch_max);
            let mut m = 1.0 + s * depth * (arc((t - t_first) / span) + pitch) + a * SUPPORT_ACCENT * accent_at(t);
            if natural > 0.0 {
                // Swell into the stressed part of a vowel, release toward the
                // next consonant. A melisma spends one breath across its notes.
                if k < first || k >= next {
                    first = k;
                    while first > 0 && melisma(&notes[first].syl) {
                        first -= 1;
                    }
                    next = k + 1;
                    while next < notes.len() && melisma(&notes[next].syl) {
                        next += 1;
                    }
                }
                let len = starts.get(next).copied().unwrap_or(t_last) - starts[first];
                if len < 0.38 && first == k && next == k + 1 && !melisma(&notes[k].syl)
                    && notes.len() > 1 && super::planner::is_vowel(&notes[k].syl.nucleus.ipa, o.body)
                {
                    let quick = 1.0 - smoothstep(0.22, 0.38, len);
                    m += natural * s * quick * short_accent(notes, k, beat_pos[k], a);
                }
                if len > 0.28 {
                    let u = clamp((t - starts[first]) / len, 0.0, 1.0);
                    let strong = notes[first].syl.nucleus.stress == Some(1) || next == notes.len();
                    let strength = if strong { 0.30 } else { 0.22 };
                    // Lead on a stressed syllable, lean later on an
                    // unstressed one. One peak for the whole tie.
                    let accent = if strong { 0.42 } else { 0.54 };
                    let peak = accent + 0.07 * note_variety(first, notes[first].midi).0;
                    let swell = if u < peak { smooth(u / peak) } else { smooth((1.0 - u) / (1.0 - peak)) };
                    m += natural * s * smoothstep(0.28, 0.70, len) * strength * (swell - 0.5);
                    if next == notes.len() && carry > 0.0 {
                        m += 0.20 * carry * smoothstep(peak, 1.0, u);
                    }
                }
            }
            let ramp_in = if i == 0 { b.ramp_in } else { t - ts[i - 1] };
            let ramp_out = if i == last { b.ramp_out } else { ts[i + 1] - t };
            Gesture::new(t, t, ramp_in, ramp_out, b.strength, Targets::default().with(ControlKey::BREATH, m)).label("breath")
        })
        .collect();
    gestures.splice(at..=at, knots);
}

/// Where the tongue body heads in a closing rhyme's vowel before its nasal coda closes, and how
/// strongly against the vowel (see [`CLOSING_VELAR`], [`CLOSING_ALVEOLAR`]). The places are head
/// positions (template cm) reached during the vowel, so they are taken into the jaw's frame at the
/// vowel's jaw (the vowel as sung, at `openness`).
fn coda_approach(coda: &str, vowel: &str, body: BodyMix, openness: f64) -> Option<(f64, Targets)> {
    // (no vowel there: the tongue as at rest, held at a consonant's jaw)
    let v = sung_vowel_artic(vowel, body, openness).unwrap_or_default();
    let g = |k: ArticKey, rest: f64| v.get(k).unwrap_or(rest);
    let jaw = g(ArticKey::Jaw, HELD_JAW);
    let head = tongue_body_in_head(jaw, g(ArticKey::TbX, NEUTRAL.tb_x), g(ArticKey::TbY, NEUTRAL.tb_y));
    let in_jaw = |x: f64, y: f64| tongue_body_in_jaw(jaw, x, y);
    match coda {
        "ŋ" => {
            let mut t = Targets::default();
            // up toward the velum, unless the vowel's body is already close under it (ong, ing:
            // any higher and the vowel itself is choked off before the coda)
            let rise = head.y < 6.95;
            // and back to the velar closure's place from a front vowel (英 ying [iə̃ŋ]: before, the
            // tongue closed where [i] was and slid back inside the murmur)
            let back = head.x > 3.0;
            let to = in_jaw(if back { 2.83 } else { head.x }, if rise { 7.95 } else { head.y });
            if rise {
                t = t.with(ArticKey::TbY, to.y);
            }
            if back {
                t = t.with(ArticKey::TbX, to.x);
            }
            (rise || back).then_some((CLOSING_VELAR, t))
        }
        "n" => {
            let to = in_jaw(3.2, 7.4);
            Some((CLOSING_ALVEOLAR, Targets::default().with(ArticKey::TbX, to.x).with(ArticKey::TbY, to.y)))
        }
        _ => None,
    }
}

/// A consonant's own closure: the targets of the articulators that make it.
fn closure(ipa: &str, body: BodyMix) -> Option<Targets> {
    let def = phoneme(ipa, body)?;
    let mut t = Targets::default();
    for (k, v) in def.targets.iter().filter(|(k, _)| def.dominant.contains(k)) {
        t = t.with(k, v);
    }
    Some(t)
}

/// The syllable whose coda ends a melisma chain starting at note k.
fn last_of_chain(notes: &[SungNote], k: usize) -> &Syllable {
    let mut b = k;
    while b > 0 && melisma(&notes[b].syl) {
        b -= 1;
    }
    &notes[b].syl
}

/// Live: gestures relative to "now" (the planner's 60 ms lead is mostly taken back).
const LIVE_T0: f64 = -0.045;
/// a held vowel lasts at most this long (s)
const HOLD: f64 = 30.0;

/// Consonants kept on each side of a live syllable's vowel (longer clusters are cut).
pub const MAX_CLUSTER: usize = 8;

/// A consonant held inline, with the marks of its [`Segment`] that sung consonants keep.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LiveConsonant {
    pub ipa: Label,
    /// the front end's duration (s), as [`Segment::dur`]
    pub dur: Option<f64>,
    pub aspirated: Option<bool>,
    pub vot: Option<f64>,
    pub short_ramp: Option<bool>,
    pub palatalized: Option<bool>,
    pub breathy: Option<bool>,
    pub lateral_release: bool,
}

/// Consonants held inline.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cluster {
    n: u8,
    cs: [LiveConsonant; MAX_CLUSTER],
}

impl Cluster {
    fn from_segments(segs: &[Segment]) -> Cluster {
        let mut c = Cluster::default();
        for (slot, s) in c.cs.iter_mut().zip(segs) {
            *slot = LiveConsonant { ipa: Label::new(&s.ipa), dur: s.dur, aspirated: s.aspirated, vot: s.vot, short_ramp: s.short_ramp, palatalized: s.palatalized, breathy: s.breathy, lateral_release: s.lateral_release };
            c.n += 1;
        }
        c
    }

    pub fn iter(&self) -> impl Iterator<Item = &LiveConsonant> {
        self.cs[..self.n as usize].iter()
    }

    pub fn is_empty(&self) -> bool {
        self.n == 0
    }
}

/// A [`Syllable`] as the live planners need it: `Copy`, so holding one costs no allocation and a
/// note's coda outlives a change of lyrics.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LiveSyllable {
    pub onset: Cluster,
    /// vowel (a diphthong stays one nucleus: "aɪ")
    pub nucleus: Label,
    /// the nucleus's marks, as [`Segment`]'s
    pub nasalized: Option<bool>,
    pub breathy: Option<bool>,
    pub coda: Cluster,
    /// continue the previous syllable's vowel at a new pitch
    pub melisma: bool,
}

impl LiveSyllable {
    /// Sung when the lyrics are empty.
    pub fn ah() -> LiveSyllable {
        LiveSyllable { onset: Cluster::default(), nucleus: Label::new("ɑ"), nasalized: None, breathy: None, coda: Cluster::default(), melisma: false }
    }
}

impl From<&Syllable> for LiveSyllable {
    fn from(s: &Syllable) -> LiveSyllable {
        let mut onset = Cluster::from_segments(&s.onset);
        if s.held_onset && !onset.is_empty() {
            onset.cs[0].dur = None;
        }
        LiveSyllable {
            onset,
            nucleus: Label::new(s.live_hold.as_deref().unwrap_or(&s.nucleus.ipa)),
            nasalized: s.nucleus.nasalized,
            breathy: s.nucleus.breathy,
            coda: Cluster::from_segments(&s.coda),
            melisma: s.melisma == Some(true) && s.live_hold.is_none(),
        }
    }
}

/// [`NoteOnOptions`] over a [`LiveSyllable`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LiveNoteOn {
    pub body: BodyMix,
    pub vibrato: f64,
    pub tag: f64,
    /// the previous note of a legato pair: its syllable and MIDI note
    pub legato_from: Option<(LiveSyllable, f64)>,
    /// the sung vowels' openness 0..1, as `SongOptions::openness` (0 = the spoken vowels)
    pub openness: f64,
    /// the sung resonance posture, as [`style_posture`] resolves it (before the audio thread)
    pub posture: Option<SungPosture>,
    /// head register 0..1, as `SongOptions::register`
    pub register: f64,
    /// the passaggio, as [`passaggio`] resolves it for the body and style (before the audio thread)
    pub passaggio: Passaggio,
    /// the vowels adapted to the pitch, as [`pitch_adapt`] resolves it (before the audio thread)
    pub pitch_adapt: Option<PitchAdapt>,
    /// the vibrato's rate multiplier (1: the voice's own rate), as [`shaped_vibrato_style`] resolves
    /// it; its depth factor goes into `vibrato`
    pub vibrato_rate: f64,
}

/// The planner's input for one live note.
type LiveSegments<'a> = SmallVec<[TimedSegment<'a>; super::planner::INLINE_SEGMENTS]>;

/// Sung consonants, as [`consonants`]: the front end's duration, or shorter than spoken ones (see
/// [`cdur`]).
fn push_consonants<'a>(out: &mut LiveSegments<'a>, c: &'a Cluster, body: BodyMix, k: f64) {
    for c in c.iter() {
        let ipa = c.ipa.as_str();
        out.push(TimedSegment { ipa, dur: c.dur.unwrap_or_else(|| cdur(ipa, body, k)), aspirated: c.aspirated, vot: c.vot, short_ramp: c.short_ramp, palatalized: c.palatalized, breathy: c.breathy, lateral_release: c.lateral_release, ..Default::default() });
    }
}

/// A sung vowel (or one part of a nucleus) at the note's pitch, with the nucleus's marks, as
/// [`nucleus_part`].
fn live_nucleus_part<'a>(ipa: &'a str, dur: f64, hz: f64, syl: &LiveSyllable) -> TimedSegment<'a> {
    TimedSegment { ipa, dur, stress: Some(1), f0: Some(hz), nasalized: syl.nasalized, breathy: syl.breathy, ..Default::default() }
}

/// What follows a held vowel: a falling diphthong's (or a triphthong's) glide at the note's pitch
/// (a rising one already holds its vowel), and the coda.
fn push_tail<'a>(out: &mut LiveSegments<'a>, syl: &'a LiveSyllable, body: BodyMix, hz: f64) {
    if let Some(b) = offglide(syl.nucleus.as_str()) {
        out.push(live_nucleus_part(b, 0.07, hz, syl));
    }
    push_consonants(out, &syl.coda, body, 0.7);
}

/// Key pressed: sing the previous syllable's glide and coda if it is still sounding (legato),
/// then this syllable's onset, then its vowel held open-ended. Every gesture gets `tag`; the
/// pitch and vibrato get `tag + 1`, so a melisma can change pitch without ending the vowel.
/// Appends to `out`.
pub fn plan_note_on_into(syl: &LiveSyllable, midi: f64, o: &LiveNoteOn, out: &mut Vec<Gesture>) {
    let hz = midi_to_hz(midi);
    let mut segs = LiveSegments::new();
    if let Some((from, from_midi)) = &o.legato_from {
        push_tail(&mut segs, from, o.body, midi_to_hz(*from_midi));
    }
    push_consonants(&mut segs, &syl.onset, o.body, 0.7);
    let nucleus = syl.nucleus.as_str();
    // a rising nucleus's medial glide ends the onset
    if let Some(a) = onglide(nucleus) {
        segs.push(live_nucleus_part(a, MEDIAL_GLIDE, hz, syl));
    }
    segs.push(live_nucleus_part(held_vowel(nucleus), HOLD, hz, syl));
    let first = out.len();
    let timing = plan_timed(segs.into_iter(), &PlanOptions { body: o.body, t0: LIVE_T0, f0: Some(hz), intonation: Some(Intonation::Flat), open_end: Some(true), openness: (o.openness > 0.0).then_some(o.openness), posture: o.posture, pitch_adapt: o.pitch_adapt, ..Default::default() }, out, None);
    for g in &mut out[first..] {
        g.tag = Some(if g.targets.has(ControlKey::F0) { o.tag + 1.0 } else { o.tag });
    }
    out.push(vibrato_gesture(timing.last.0, timing.last.1, o.vibrato, Some(o.tag + 1.0)));
    push_live_vibrato_rate(timing.last.0, timing.last.1, o.vibrato_rate, o.tag, out);
    // the register goes with the pitch (tag + 1: a melisma moves both); a legato note's comes in as
    // the note before's lets go (released now, over the same ramp)
    let prev = o.legato_from.as_ref().map(|(_, m)| head_ness(o.register, *m, o.passaggio, None));
    push_live_register(head_ness(o.register, midi, o.passaggio, prev), o.tag, out);
}

/// A live note's vibrato rate multiplier over its vowel (tag + 1, with the pitch and the vibrato):
/// nothing at ×1.
fn push_live_vibrato_rate(t0: f64, t1: f64, rate: f64, tag: f64, out: &mut Vec<Gesture>) {
    if rate != 1.0 && rate > 0.0 {
        out.push(Gesture::new(t0, t1, 0.05, 0.06, VIBRATO_RATE_STRENGTH, Targets::default().with(ControlKey::VIBRATO_RATE, rate)).label("vibrato rate").tag(tag + 1.0));
    }
}

/// A live note's register, from now until it is released (tag + 1), ramping in over
/// [`REGISTER_RAMP`]: none in chest voice.
fn push_live_register(r: f64, tag: f64, out: &mut Vec<Gesture>) {
    if r > 0.0 {
        out.push(Gesture::new(REGISTER_RAMP, HOLD, REGISTER_RAMP, REGISTER_RAMP, REGISTER_STRENGTH, Targets::default().with(ControlKey::REGISTER, r)).label("register").tag(tag + 1.0));
    }
}

/// [`MelismaOptions`] resolved for the audio thread.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LiveMelisma {
    pub vibrato: f64,
    pub tag: f64,
    /// Previous pitch of the vowel, for the same register shift as legato.
    pub from_midi: Option<f64>,
    /// as `LiveNoteOn::register` and `LiveNoteOn::passaggio`
    pub register: f64,
    pub passaggio: Passaggio,
    /// as `LiveNoteOn::vibrato_rate` (0 is taken as 1)
    pub vibrato_rate: f64,
}

/// Melisma, live: the held vowel moves to a new pitch (release tag + 1 first), and its register
/// with it. Appends to `out`.
pub fn plan_melisma_into(midi: f64, o: &LiveMelisma, out: &mut Vec<Gesture>) {
    let LiveMelisma { vibrato, tag, .. } = *o;
    out.push(Gesture::new(0.0, HOLD, 0.05, 0.06, 6.0, Targets::default().with(ControlKey::F0, midi_to_hz(midi))).label("pitch").tag(tag + 1.0));
    out.push(vibrato_gesture(0.0, HOLD, vibrato, Some(tag + 1.0)));
    push_live_vibrato_rate(0.0, HOLD, o.vibrato_rate, tag, out);
    let prev = o.from_midi.map(|m| head_ness(o.register, m, o.passaggio, None));
    push_live_register(head_ness(o.register, midi, o.passaggio, prev), tag, out);
}

/// Key released: the diphthong's glide and the coda (release the note's tags first). Appends to
/// `out`; nothing when the syllable ends on its vowel.
pub fn plan_note_off_into(syl: &LiveSyllable, midi: f64, body: BodyMix, out: &mut Vec<Gesture>) {
    let hz = midi_to_hz(midi);
    let mut segs = LiveSegments::new();
    push_tail(&mut segs, syl, body, hz);
    if segs.is_empty() {
        return;
    }
    plan_timed(segs.into_iter(), &PlanOptions { body, t0: LIVE_T0, f0: Some(hz), intonation: Some(Intonation::Flat), ..Default::default() }, out, None);
}

/// The previous note of a legato pair.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LegatoFrom {
    pub syl: Syllable,
    pub midi: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NoteOnOptions {
    pub body: BodyMix,
    pub vibrato: f64,
    pub tag: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legato_from: Option<LegatoFrom>,
    /// as `SongOptions::openness`
    #[serde(default)]
    pub openness: f64,
    /// as `SongOptions::style`
    #[serde(default)]
    pub style: String,
    /// as `SongOptions::posture`
    #[serde(default)]
    pub posture: Option<f64>,
    /// as `SongOptions::nasal`
    #[serde(default)]
    pub nasal: f64,
    /// as `SongOptions::register`
    #[serde(default)]
    pub register: f64,
    /// as `SongOptions::pitch_adapt`
    #[serde(default)]
    pub pitch_adapt: f64,
    /// as `SongOptions::vibrato_shape`: the style's vibrato depth and rate (an open-ended note has
    /// no growth, quickening or variety)
    #[serde(default)]
    pub vibrato_shape: f64,
}

/// As in a song, crossfade from straight tone. Ramping a lone target
/// against the resting weight already gives 93% depth on the attack.
/// Keep both scales for edits from zero and release both with the pitch.
fn keep_live_vibrato_shape(gestures: &mut Vec<Gesture>, style: VibratoStyle) {
    if style == VibratoStyle::PLAIN {
        return;
    }
    if let Some(g) = gestures.iter_mut().find(|g| g.targets.has(ControlKey::VIBRATO)) {
        g.vibrato_scale = Some(style.depth);
        let start = g.t0 - g.ramp_in;
        let mut straight = Gesture::new(start, start, 0.06, g.ramp_in, g.strength, Targets::default().with(ControlKey::VIBRATO, 0.0)).label("vibrato");
        straight.vibrato_scale = Some(0.0);
        straight.tag = g.tag;
        gestures.push(straight);
    }
}

/// [`plan_note_on_into`] over a [`Syllable`].
pub fn plan_note_on(syl: &Syllable, midi: f64, o: &NoteOnOptions) -> Vec<Gesture> {
    let mut out = Vec::new();
    let legato_from = o.legato_from.as_ref().map(|l| (LiveSyllable::from(&l.syl), l.midi));
    let v = shaped_vibrato_style(&o.style, o.vibrato_shape);
    let live = LiveNoteOn {
        body: o.body,
        vibrato: if v == VibratoStyle::PLAIN { o.vibrato } else { o.vibrato * v.depth },
        tag: o.tag,
        legato_from,
        openness: o.openness,
        posture: style_posture(&o.style, o.posture.unwrap_or(1.0), o.nasal),
        register: o.register,
        passaggio: passaggio(o.body, &o.style),
        pitch_adapt: pitch_adapt(o.pitch_adapt, o.body, &o.style),
        vibrato_rate: v.rate,
    };
    plan_note_on_into(&syl.into(), midi, &live, &mut out);
    keep_live_vibrato_shape(&mut out, v);
    out
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MelismaOptions {
    pub vibrato: f64,
    pub tag: f64,
    /// Key that is sounding when the held vowel changes pitch.
    #[serde(default)]
    pub from_midi: Option<f64>,
    /// as `NoteOnOptions::register` (with the body and style, for the passaggio)
    #[serde(default)]
    pub register: f64,
    #[serde(default)]
    pub body: BodyMix,
    #[serde(default)]
    pub style: String,
    /// as `NoteOnOptions::vibrato_shape`
    #[serde(default)]
    pub vibrato_shape: f64,
}

/// [`plan_melisma_into`].
pub fn plan_melisma(midi: f64, o: &MelismaOptions) -> Vec<Gesture> {
    let v = shaped_vibrato_style(&o.style, o.vibrato_shape);
    let mut out = Vec::with_capacity(if v == VibratoStyle::PLAIN { 3 } else { 5 });
    let vibrato = if v == VibratoStyle::PLAIN { o.vibrato } else { o.vibrato * v.depth };
    plan_melisma_into(midi, &LiveMelisma { vibrato, tag: o.tag, from_midi: o.from_midi, register: o.register, passaggio: passaggio(o.body, &o.style), vibrato_rate: v.rate }, &mut out);
    keep_live_vibrato_shape(&mut out, v);
    out
}

/// [`plan_note_off_into`] over a [`Syllable`].
pub fn plan_note_off(syl: &Syllable, midi: f64, body: BodyMix) -> Vec<Gesture> {
    let mut out = Vec::new();
    plan_note_off_into(&syl.into(), midi, body, &mut out);
    out
}
