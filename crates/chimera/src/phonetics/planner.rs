//! Segment sequence → gestural score. Timing and phonation are articulatory: aspiration is a
//! glottal opening gesture peaking at the release (VOT emerges), nasality is velum lowering with
//! anticipation, coarticulation comes from overlapping vowel gestures beneath consonant gestures.
//!
//! Most planners allocate and run off the audio thread. [`plan_timed`] (live notes) and
//! [`oral_gestures_into`] (the beat sequencer) build into a caller's `Vec` and allocate nothing
//! once it has capacity, for up to [`INLINE_SEGMENTS`] segments.

use super::durations::{SegInfo, speech_durations};
use super::inventory::{Glottal, HELD_JAW, Manner, PhonemeDef, Voicing, dental_closure, phoneme};
use super::syllables::is_english_onset;
use super::{Intonation, Plan, PlannedSegment, Segment};
use crate::anatomy::human::{ArticKey, ArticPatch, BodyMix, BodyName, tongue_body_in_head, tongue_body_in_jaw};
use crate::control::score::{ControlKey, Gesture, Targets};
use crate::math::{clamp, js_max, js_min, js_round};
use serde::{Deserialize, Serialize};
use smallvec::SmallVec;
use std::collections::BTreeMap;
use std::sync::OnceLock;

/// label of the end-of-breath-group abduction (a live note can drop it when the next one starts)
pub const EXHALE_LABEL: &str = "exhale";
/// A complete phrase release stays open this long after the last
/// segment before the closing ramp. Shared with the score reader.
const EXHALE_HOLD: f64 = 0.100;
const EXHALE_CLOSE: f64 = 0.060;
const QUICK_VOICED: f64 = 0.045;
const QUICK_UNVOICED: f64 = 0.015;
/// Oral constriction and partial abduction that still permit voicing.
pub(crate) const VOICED_FRICATION_LABEL: &str = "voiced frication";
/// The light, short-ramp strike used for sung Japanese /ɾ/.
pub(crate) const LIGHT_TAP_SPEED: f64 = 1.8;
/// The end of a sung phrase on a vowel or sonorant (s): the folds are fully apart this long after
/// the last segment's end, having parted over `LET_GO_OPENING` before that; the breath stays on
/// for `LET_GO_BREATH` after the end. Trained singers' notes fall from -3 to -20 dB in about 50 ms
/// and stop about 90 ms after -3 dB (8,095 releases in VocalSet and GTSinger).
const LET_GO_OPEN_AT: f64 = 0.06;
const LET_GO_OPENING: f64 = 0.15;
const LET_GO_BREATH: f64 = 0.015;
/// the opening's gesture strength: low enough that the folds follow its ramp (the voice takes a
/// gesture's glottal opening in full from a weight of 2, which a strength of 6 reaches at a third
/// of its activation, about 39 % of the way along the cosine ramp's time)
const LET_GO_STRENGTH: f64 = 2.0;
/// The shortest final note (its vowel and the sonorants that close it, s) the folds let go of
/// this way. The opening starts `LET_GO_OPENING - LET_GO_OPEN_AT` (90 ms) before
/// the phrase's end; on a shorter note it would start before the note has sounded and the whole
/// note comes out quiet and breathy. Under twice that lead the phrase ends as it did before.
const LET_GO_ROOM: f64 = 2.0 * (LET_GO_OPENING - LET_GO_OPEN_AT);

/// Only recognize a complete release at the end of a separately
/// planned phrase. An internal one may already have a shorter hold but
/// still have its full closing ramp. The bool says to check the breath
/// too: a stop with 30 ms removed can look like a short voiced release.
pub(crate) fn exhale_end(g: &Gesture) -> Option<(f64, bool)> {
    if g.ramp_out != EXHALE_CLOSE || g.tag.is_some() || g.strength <= 0.0
        || g.release_hold.is_some() || g.label_str() != EXHALE_LABEL
    {
        return None;
    }
    let end = g.t1 - EXHALE_HOLD;
    let matches = |offset: f64| (g.t0 - end - offset).abs() < 1e-6;
    if g.ramp_in > 0.08 {
        matches(LET_GO_OPEN_AT).then_some((end, false))
    } else {
        let voiced = matches(QUICK_VOICED);
        (voiced || matches(QUICK_UNVOICED)).then_some((end, voiced))
    }
}

/// The breath gesture's ramps (s): in before its start, out after its end (an utterance that is not
/// `open_end`).
pub const BREATH_RAMP_IN: f64 = 0.04;
pub const BREATH_RAMP_OUT: f64 = 0.05;
/// How long a sung phrase's breath lasts past its last segment's end, its ramp out included, at
/// most (s): a phrase the folds let go of keeps it `LET_GO_BREATH` longer.
pub const SUNG_BREATH_TAIL: f64 = LET_GO_BREATH + BREATH_RAMP_OUT;

/// when a sung phrase's breath reaches full drive, after the plan start (its first segment starts at 0.06)
const BREATH_SUNG_AT: f64 = 0.06;

/// How far a voiced fricative's folds part (cm², scaled with the body in the voice). Frication and
/// voicing share the lung pressure, which takes a glottis about as wide as the constriction
/// (Stevens 1971; Elie & Laprie's "regime B"). Here that is a mean glottal area of about 0.13 cm²,
/// through constrictions of 0.10-0.18. The pressure behind the constriction then rises and the
/// voicing weakens by itself, most in /z/, whose constriction is the narrowest. 0.12-0.14 match the
/// TSP speakers' voicing better; `an_f_does_not_click` stops them (hill-climb log, experiments 23 and 32).
const VOICED_FRICATIVE_OPENING: f64 = 0.09;
/// /ð/ after a nasal keeps a small opening: the speakers' has no dip there, nasal level throughout, and
/// this reads about their level (hill-climb log, experiment 24).
const DH_OPENING: f64 = 0.035;

const VOWEL_KEYS: [ArticKey; 9] = [ArticKey::TbX, ArticKey::TbY, ArticKey::Jaw, ArticKey::LipAp, ArticKey::LipProt, ArticKey::LipWidth, ArticKey::Root, ArticKey::Larynx, ArticKey::TtCurl];

/// One calibrated vowel of `vowelTargets.generated.json`.
#[derive(Clone, Debug, Deserialize)]
pub struct VowelTarget {
    pub artic: ArticPatch,
    #[serde(default)]
    pub formants: Vec<f64>,
}

/// body name → IPA → calibrated vowel
pub type VowelTable = BTreeMap<String, BTreeMap<String, VowelTarget>>;

/// The calibrated vowel table (parsed once).
pub fn vowel_table() -> &'static VowelTable {
    static T: OnceLock<VowelTable> = OnceLock::new();
    T.get_or_init(|| serde_json::from_str(include_str!("vowelTargets.generated.json")).expect("vowelTargets.generated.json"))
}

/// Diphthongs and r-coloured vowels expand to vowel sequences. American /eɪ oʊ/ glide toward
/// [i u] (Hillenbrand et al. 1995: /e/ F2 rises ~150 Hz, /o/ F1 falls with F2 steady); with
/// [ɪ ʊ] as targets they barely moved (/e/ and /ɪ/ share F2) and sounded like the steady
/// [eː oː] of Indian English. The other offglides undershoot toward [ɪ ʊ].
pub fn expand(ipa: &str) -> Option<&'static [&'static str]> {
    Some(match ipa {
        "aɪ" => &["a", "ɪ"],
        "aʊ" => &["a", "ʊ"],
        "ɔɪ" => &["ɔ", "ɪ"],
        "eɪ" => &["e", "i"],
        "oʊ" => &["o", "u"],
        // Spanish falling diphthongs (real offglides [i u], as Spanish requires)
        "ai" => &["a", "i"],
        "au" => &["a", "u"],
        "ei" => &["e", "i"],
        "oi" => &["o", "i"],
        "eu" => &["e", "u"],
        "ou" => &["o", "u"],
        "ui" => &["u", "i"],
        // Finnish opening diphthongs (non-rising: both halves sing inside the note, targeting
        // mid-open [ɛ ɔ œ] so the jaw visibly opens from [i u̝ y]; `ʊɔ` avoids Mandarin's rising `uɔ`)
        "ie" => &["i", "ɛ"],
        "ʊɔ" => &["u̝", "ɔ"],
        "yœ" => &["y", "œ"],
        // Finnish closing/front diphthongs with calibrated Finnish endpoints
        "ɑ̠i" => &["ɑ̠", "i"],
        "ɑ̠u̝" => &["ɑ̠", "u̝"],

        "ou̝" => &["o", "u̝"],
        "æ̞i" => &["æ̞", "i"],
        "œi" => &["œ", "i"],
        "u̝i" => &["u̝", "i"],
        "yi" => &["y", "i"],
        "æ̞y" => &["æ̞", "y"],
        "œy" => &["œ", "y"],
        "eu̝" => &["e", "u̝"],
        "iu̝" => &["i", "u̝"],
        "ey" => &["e", "y"],
        "iy" => &["i", "y"],
        "ɚ" => &["ɝ"],
        // rising diphthongs: a short close glide into the main vowel (Mandarin's medials: 话 ua,
        // 天 iɛ, 学 yɛ), written as one nucleus so the glide sings on the beat, inside the note
        "ia" => &["i", "a"],
        "iɛ" => &["i", "ɛ"],
        "iɑ" => &["i", "ɑ"],
        "iʊ" => &["i", "ʊ"],
        "ua" => &["u", "a"],
        "uo" => &["u", "o"],
        "uɑ" => &["u", "ɑ"],
        "uə" => &["u", "ə"],
        "yɛ" => &["y", "ɛ"],
        // Mandarin's er: a central (er4: open) start, the r-colouring arriving in the held vowel
        "əɝ" => &["ə", "ɝ"],
        "aɝ" => &["a", "ɝ"],
        "uɔ" => &["u", "ɔ"],
        // Mandarin's own back u (Zee & Lee 2001: F2 ~660, English /u/'s is ~1000) as the medial glide:
        // the same compounds with `u̠` (vowel_data.rs), beside the ones above, which stay as they were
        "u̠a" => &["u̠", "a"],
        "u̠ɔ" => &["u̠", "ɔ"],
        "u̠ɑ" => &["u̠", "ɑ"],
        "u̠ə" => &["u̠", "ə"],
        "u̠aɪ" => &["u̠", "a", "ɪ"],
        "u̠eɪ" => &["u̠", "e", "i"],
        // and Mandarin's ʊ (ong, and the off-glide of ao ou iao iou, Zee & Lee: F2 ~730 where English /ʊ/ has ~1120)
        "iʊ̠" => &["i", "ʊ̠"],
        "aʊ̠" => &["a", "ʊ̠"],
        "əʊ̠" => &["ə", "ʊ̠"],
        "iaʊ̠" => &["i", "a", "ʊ̠"],
        "iəʊ̠" => &["i", "ə", "ʊ̠"],
        // a central start, Mandarin's ou ([əʊ], where English [oʊ] starts nearly at [u])
        "əʊ" => &["ə", "ʊ"],
        // triphthongs: a glide into a falling diphthong (Mandarin iao, iou, uai, uei)
        "iaʊ" => &["i", "a", "ʊ"],
        "iəʊ" => &["i", "ə", "ʊ"],
        "uaɪ" => &["u", "a", "ɪ"],
        "ueɪ" => &["u", "e", "i"],
        _ => return None,
    })
}

/// A rising nucleus (a rising diphthong or a triphthong): its first part is a short glide.
pub fn is_rising(ipa: &str) -> bool {
    matches!(ipa, "ia" | "iɛ" | "iɑ" | "iʊ" | "ua" | "uo" | "uɑ" | "uə" | "yɛ" | "uɔ" | "əɝ" | "aɝ" | "iaʊ" | "iəʊ" | "uaɪ" | "ueɪ" | "u̠a" | "u̠ɔ" | "u̠ɑ" | "u̠ə" | "u̠aɪ" | "u̠eɪ" | "iʊ̠" | "iaʊ̠" | "iəʊ̠")
}

/// A rising nucleus's on-glide (its first part), sung short at the note's start.
pub fn onglide(ipa: &str) -> Option<&'static str> {
    if is_rising(ipa) { expand(ipa).map(|p| p[0]) } else { None }
}

/// The vowel a sung note holds: a falling diphthong's first part, a rising nucleus's second, else
/// the vowel itself.
pub fn held_vowel(ipa: &str) -> &str {
    match expand(ipa) {
        Some(p) if p.len() >= 2 => p[usize::from(is_rising(ipa))],
        _ => ipa,
    }
}

/// What a held note glides off to at its end: a falling diphthong's (or a triphthong's) last part.
pub fn offglide(ipa: &str) -> Option<&'static str> {
    match expand(ipa) {
        Some(p) if p.len() == 3 || (p.len() == 2 && !is_rising(ipa)) => Some(p[p.len() - 1]),
        _ => None,
    }
}

/// The two vowel targets of a falling diphthong ("aɪ" → ("a", "ɪ"): held, then glided to), or None.
/// Rising diphthongs (Mandarin's "ua") and triphthongs aren't pairs of this kind: see [`onglide`],
/// [`held_vowel`] and [`offglide`].
pub fn diphthong_parts(ipa: &str) -> Option<(&'static str, &'static str)> {
    match expand(ipa) {
        Some(p) if p.len() == 2 && !is_rising(ipa) => Some((p[0], p[1])),
        _ => None,
    }
}

pub fn is_vowel(ipa: &str, body: BodyMix) -> bool {
    let t = vowel_table();
    body.weights().iter().any(|(b, w)| *w > 0.0 && t.get(b.as_str()).is_some_and(|t| t.contains_key(ipa))) || expand(ipa).is_some()
}

/// The calibrated articulation of a vowel for a body: between presets, the presets' calibrated
/// articulations blended by the body's weights.
pub fn vowel_artic(ipa: &str, body: BodyMix) -> Option<ArticPatch> {
    if let Some(b) = body.preset() {
        return preset_vowel_artic(ipa, b);
    }
    let w = body.weights();
    let mut parts = [(0.0, ArticPatch::default()); 3];
    for (i, (b, wi)) in w.iter().enumerate() {
        if *wi > 0.0 {
            parts[i] = (*wi, preset_vowel_artic(ipa, *b)?);
        }
    }
    Some(ArticPatch::blend(&parts))
}

// A close vowel sung as spoken has F1 near 350 Hz and sits 8-11 dB under /a/ at 220 Hz (adult
// male, held, limiter out of the way, level against /a/ at the same pitch). The jaw carries the
// tongue body (`anatomy::human::tongue_body_in_head`), so opening the jaw opens the vowel: that is
// the whole of the sung opening, but for the vowels in [`open_neighbour`].

/// The jaw's floor (cm) in a sung vowel with openness 1. Opened to it, the tongue body carried
/// down and held forward ([`sung_vowel_artic`]), a close vowel's F1 rises by about the near-close
/// step and its F2 stays (adult male, transfer function, F1 / F2 against spoken): /i/ 337 -> 421
/// (−8 %), /ɯ/ 341 -> 483 (+6 %), /u/ 378 -> 490 (+14 %, its lips opened), /y/ 300 -> 413 (−7 %).
const OPEN_JAW: f64 = 1.0;
/// How far /ɯ/'s lips sung are moved toward /u/'s: rounder, so the open mouth is tall rather than
/// flat.
const OPEN_ROUND: f64 = 0.3;
/// An open vowel sung is opened taller ("two fingers" for あ): a vowel whose spoken jaw is over
/// `TALL_FROM` cm gets `wide` = (jaw − `TALL_FROM`) / `TALL_SPAN` (0..1, so /a/'s 1.65 cm is 1)
/// of [`TALL_JAW`] on the jaw.
const TALL_FROM: f64 = 1.0;
const TALL_SPAN: f64 = 0.65;
/// The jaw added to an open vowel sung, at `wide` 1 (/a/ 1.65 -> 3.4 cm: two fingers).
const TALL_JAW: f64 = 1.75;
/// How far the jaw's opening takes the tongue body down (cm). Past it the tongue stays with the palate
/// and the mouth opens in front of it: carried all the way to 5 cm, adult male /a/ went from
/// 732 / 1456 Hz to 622 / 1652; left there it is 732 / 1516.
const TONGUE_CARRY: f64 = 2.4;
/// The lips' opening (cm) in a sung vowel: this much more than the teeth's, or for a rounded vowel
/// this share of it, which keeps it round. A close one (う: [`closeness`]) has less: at 0.8 a female
/// classical /u/ at 700 Hz was 44 Hz from /a/ in F2.
const OPEN_LIPS: f64 = 0.6;
const ROUND_LIPS: f64 = 0.8;
const CLOSE_LIPS: f64 = 0.5;
/// The vowels sung with rounded lips (by name: the child's /e/ is calibrated as protruded as an /o/).
fn is_rounded(ipa: &str) -> bool {
    matches!(ipa.chars().next(), Some('u' | 'ʊ' | 'o' | 'ɔ' | 'ɒ' | 'y' | 'ʏ' | 'ø' | 'œ' | 'ɯ' | 'ʉ' | 'ɵ' | 'ɞ'))
}
/// The lip width added to an open vowel, at `wide` 1 (1 is the spoken spread).
const WIDE_LIPS: f64 = 0.35;
/// The lips sung are not pulled sideways: a vowel whose lip width is over `UNSPREAD_FROM` (1 is
/// full spread, every unrounded vowel in the table) loses up to [`UNSPREAD_WIDTH`] of it and gains
/// up to [`UNSPREAD_PROT`] of protrusion, in proportion to how far over it is. It darkens /i/ and
/// /e/ (F2 and F3 down; see `tests/sung_openness.rs`). Width 0.2 with protrusion 0.6 went toward
/// /y/ (F2 −98, F3 −213 Hz on /i/).
const UNSPREAD_FROM: f64 = 0.5;
const UNSPREAD_WIDTH: f64 = 0.5;
const UNSPREAD_PROT: f64 = 0.3;
/// The jaw added to the other vowels sung (cm), the tongue left where it was in the head: the mouth
/// opens in front of the tongue, so the vowel holds. Adult male /e/ with the jaw 0.74 -> 1.6 cm and
/// the lips 2 cm: 464 / 1988 Hz against 472 / 2004; with the tongue carried down too, 534 / 1846.
const MOUTH_JAW: f64 = 0.8;

/// The most the teeth and lips are open (cm) while a sung consonant is made: a spoken /a/'s.
const CONSONANT_MOUTH: [(ArticKey, f64); 2] = [(ArticKey::Jaw, 1.65), (ArticKey::LipAp, 2.0)];

/// How much of a sung open vowel's opening a vowel gets (0..1), from its spoken jaw.
fn openness_of(spoken_jaw: f64) -> f64 {
    ((spoken_jaw - TALL_FROM) / TALL_SPAN).clamp(0.0, 1.0)
}

const LIP_KEYS: [ArticKey; 3] = [ArticKey::LipAp, ArticKey::LipProt, ArticKey::LipWidth];

/// Moves `keys` of `a` `share` of the way to `toward`'s (nothing if `toward` is missing).
fn move_toward(a: &mut ArticPatch, toward: Option<ArticPatch>, keys: &[ArticKey], share: f64) {
    let Some(b) = toward else { return };
    for &k in keys {
        if let (Some(x), Some(y)) = (a.get(k), b.get(k)) {
            a.set(k, x + share * (y - x));
        }
    }
}

/// A vowel sung toward its more open neighbour, and how far at openness 1. Held against a real singer's
/// (CSD, English, sixteen songs), /æ/ and the held parts of /eɪ oʊ/ were 4-9 dB short from just above
/// F1 to 1.3 kHz: the spoken targets are a raised /æ/ (F1 669 Hz, Hillenbrand et al. 1995) and close
/// /e o/. The shares are fitted to her at the Solo style's openness; え and お take them too, unmeasured.
/// /ə ɪ ɛ/ came no nearer to her that way, and her fronted /u/ is an accent, so they stay.
fn open_neighbour(ipa: &str) -> Option<(&'static str, f64)> {
    Some(match ipa {
        "e" => ("ɛ", 0.6),
        "o" => ("ɔ", 1.1),
        "æ" => ("a", 0.5),
        _ => return None,
    })
}

/// Japanese's own vowels but あ: the mouth opens and the tongue stays with the palate, so い and う keep their
/// F1. Carried down as the others' are, い went 324 -> 377 Hz and う 395 -> 495 at the Solo style's openness
/// (adult male), where the singer of PJS has about 275 and 325 below C4 (99 songs).
fn holds_the_tongue(ipa: &str) -> bool {
    matches!(ipa, "i\u{31d}" | "ɯ̠" | "e̞" | "o\u{31d}")
}

/// A vowel's articulation as sung: `openness` 0..1 (NaN is 0) keeps every vowel's jaw at least
/// [`OPEN_JAW`] open, opens an open vowel taller ([`TALL_JAW`]) and the others' mouth in front of the tongue
/// ([`MOUTH_JAW`]), the lips with the teeth ([`OPEN_LIPS`], [`ROUND_LIPS`]), takes the spread
/// out of the lips ([`UNSPREAD_WIDTH`], [`UNSPREAD_PROT`]) and rounds /ɯ/'s a little
/// ([`OPEN_ROUND`]), all in proportion. The jaw carries the tongue body down; it is held forward,
/// where it was in the head, so the opening does not narrow the pharynx (carried back as well, /ɔ/'s
/// pharynx went 0.65 -> 0.49 cm² and Mandarin /u̠/ closed). See [`open_neighbour`]
/// for the vowels opened further. 0 is [`vowel_artic`].
pub fn sung_vowel_artic(ipa: &str, body: BodyMix, openness: f64) -> Option<ArticPatch> {
    let w = if openness.is_nan() { 0.0 } else { openness.clamp(0.0, 1.0) };
    let mut a = vowel_artic(ipa, body)?;
    if w > 0.0 {
        if let Some((toward, share)) = open_neighbour(ipa) {
            move_toward(&mut a, vowel_artic(toward, body), &ArticKey::ALL, js_min(1.0, share * w));
        }
        let spoken_jaw = a.get(ArticKey::Jaw);
        if ipa.starts_with('ɯ') {
            move_toward(&mut a, vowel_artic("u", body), &LIP_KEYS, OPEN_ROUND * w);
        }
        if let Some(j) = a.get(ArticKey::Jaw) {
            a.set(ArticKey::Jaw, js_max(j, OPEN_JAW * w));
        }
        // an open vowel opened taller: "two fingers" for /a/, three above the passaggio ([`PitchAdapt`])
        let wide = spoken_jaw.map_or(0.0, openness_of);
        let apical = matches!(ipa, "ɨ" | "ɿ" | "ʅ");
        // the tongue body goes down with the jaw as far as `carried`, held forward
        if let (Some(j0), Some(j)) = (spoken_jaw, a.get(ArticKey::Jaw)) {
            let tall = j + TALL_JAW * w * wide;
            let carried = if holds_the_tongue(ipa) { j0 } else { js_min(tall, js_max(j0, TONGUE_CARRY)) };
            let jaw = tall + if apical { 0.0 } else { MOUTH_JAW * w * (1.0 - wide) };
            a.set(ArticKey::Jaw, j0);
            open_jaw_to(&mut a, jaw, carried - j0);
        }
        // the lips open with the teeth, or the mouth is a slit in front of an open jaw (お's were 4 mm)
        if let (Some(j), Some(l), false) = (a.get(ArticKey::Jaw), a.get(ArticKey::LipAp), apical) {
            let open = if is_rounded(ipa) {
                let close = table_f1(ipa, body).zip(table_f1("a", body)).map_or(0.0, |(f1, f1_a)| closeness(f1, f1_a));
                (ROUND_LIPS + (CLOSE_LIPS - ROUND_LIPS) * close) * j
            } else {
                OPEN_LIPS + j
            };
            a.set(ArticKey::LipAp, l + w * js_max(0.0, open - l));
        }
        // the lips not pulled sideways (the rounded vowels, /ɯ/ after its rounding, are left, and
        // so are the close central and apical vowels, whose spread lips are their contrast with
        // the rounded ones: it took /ɨ/'s F2 1376 -> 1323 Hz, past the 15 % its opening may move
        // it, and /ʅ/'s F3 2085 -> 1873, toward /ɝ/)
        if let (Some(lw), Some(lp), false) = (a.get(ArticKey::LipWidth), a.get(ArticKey::LipProt), apical) {
            let unspread = ((lw - UNSPREAD_FROM) / UNSPREAD_FROM).clamp(0.0, 1.0);
            if wide > 0.5 && unspread > 0.0 {
                // a tall mouth is a wide one too
                a.set(ArticKey::LipWidth, lw + WIDE_LIPS * w * wide);
            } else if unspread > 0.0 {
                a.set(ArticKey::LipWidth, lw - UNSPREAD_WIDTH * w * unspread);
                a.set(ArticKey::LipProt, lp + UNSPREAD_PROT * w * unspread);
            }
        }
    }
    Some(a)
}

fn preset_vowel_artic(ipa: &str, body: BodyName) -> Option<ArticPatch> {
    let t = vowel_table();
    let v = t.get(body.as_str()).and_then(|b| b.get(ipa)).or_else(|| t.get("male").and_then(|m| m.get(ipa)))?;
    let mut out = ArticPatch::default();
    for k in VOWEL_KEYS {
        if let Some(x) = v.artic.get(k) {
            out.set(k, x);
        }
    }
    // a rhotic's tip is raised and curled back, not resting behind the teeth: without its
    // calibrated position the tip stayed down and /ɝ/'s F3 sat ~15–20 % high (weakly rhotic). The
    // apical vowels are made with the tongue tip, at the place of the sibilant before them (ʅ
    // curled, ɿ not): their tip is part of the vowel too
    if v.artic.get(ArticKey::TtCurl).unwrap_or(0.0) > 0.05 || ipa == "ɿ" {
        if let Some(x) = v.artic.get(ArticKey::TtX) {
            out.set(ArticKey::TtX, x);
        }
        if let Some(x) = v.artic.get(ArticKey::TtY) {
            out.set(ArticKey::TtY, x);
        }
    }
    Some(out)
}

/// Parse the vowel and consonant tables now (so nothing initialises lazily on the audio thread).
pub fn init() {
    vowel_table();
    super::inventory::init();
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanOptions {
    pub body: BodyMix,
    /// voice-clock start time (s)
    pub t0: f64,
    /// language front end, for shared-IPA duration differences
    #[serde(default)]
    pub lang: super::syllables::Lang,
    /// speaking-rate multiplier (>1 = faster)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rate: Option<f64>,
    /// baseline pitch (Hz)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub f0: Option<f64>,
    /// "statement" (final fall) or "question" (final rise)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intonation: Option<Intonation>,
    /// pitch excursion for stressed syllables (fraction)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accent: Option<f64>,
    /// the last segment is held open-ended (a sung note): no end-of-breath release
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open_end: Option<bool>,
    /// a sung phrase (`plan_song`): consonants given a pitch hold it, and pitch ramps shrink to
    /// fit short notes. Speech and live notes leave it unset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sung: Option<bool>,
    /// English speech or plain IPA Speak input: contextual aspiration and weak-vowel timing.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub english_speech: bool,
    /// sung vowels' openness 0..1 (`sung_vowel_artic`): unset or 0, the spoken vowels
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub openness: Option<f64>,
    /// sung vowels' resonance posture ([`SungPosture`]): unset, the vowels' own
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub posture: Option<SungPosture>,
    /// sung vowels adapted to their pitch ([`PitchAdapt`]): unset, not
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pitch_adapt: Option<PitchAdapt>,
}

/// A sung resonance posture: the throat a style sings with, set on every vowel's target (after
/// [`sung_vowel_artic`]), so it holds through a legato phrase, whose vowel gestures overlap
/// across its consonants. See `sing::style_posture` for the presets and what they measure.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SungPosture {
    /// the larynx height the vowels are pulled toward (cm, below 0 = lowered)
    pub larynx: f64,
    /// 0..1: the share of the way each vowel's own larynx goes to `larynx` (1: every vowel sung
    /// at the one height)
    pub pull: f64,
    /// added to each vowel's tongue root (cm, above 0 = forward, the pharynx wider)
    pub root: f64,
    /// the epilarynx narrowing (0..1, the singer's formant); 0 leaves it unset
    pub epilarynx: f64,
    /// Share of the live Ring setting retained alongside this target.
    pub ring_base: f32,
    /// the velum port on the vowels (cm²); 0 leaves it unset (closed)
    pub velum: f64,
}

impl SungPosture {
    /// The posture on one vowel's articulation (the velum is a gesture of its own: see `plan_timed`).
    pub fn apply(&self, a: &mut ArticPatch) {
        if let Some(l) = a.get(ArticKey::Larynx) {
            a.set(ArticKey::Larynx, l + self.pull * (self.larynx - l));
        }
        if let Some(r) = a.get(ArticKey::Root) {
            a.set(ArticKey::Root, r + self.root);
        }
        if self.epilarynx > 0.0 {
            a.set(ArticKey::Epilarynx, self.epilarynx);
        }
    }
}

// ---- pitch adaptation: the sung vowel's shape follows the note's pitch (`PlanOptions::pitch_adapt`)

/// A note's sung vowel adapted to its pitch ([`PitchAdapt::apply`]), resolved before planning (and
/// before the audio thread): how much (`amount` 0..1), and the passaggio zone and style direction
/// the sung part above the zone takes (see `sing::passaggio`, `sing::style_cover`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PitchAdapt {
    /// 0..1: how much of the adaptation (0 = none)
    pub amount: f64,
    /// the passaggio zone's centre (MIDI) and width (semitones), as the register's
    pub centre: f64,
    pub width: f64,
    /// −1..1: above the zone, a "cover" (> 0: the larynx lower, the lips rounder, F1 down a few %)
    /// or an "open" sound (< 0: the larynx higher, the mouth wider)
    pub cover: f64,
}

/// F1 is kept at least this far above the note's f0 (ratio): the estimate below is rough (±30 Hz),
/// so a little margin puts the real F1 at or above f0.
const ADAPT_TARGET: f64 = 1.08;
/// The opening at full adaptation: the jaw this much further open (cm, to at most
/// [`ADAPT_JAW_MAX`]), the tongue body carried down with it (held forward, as the openness rule
/// does) and [`ADAPT_TONGUE`] further down in the head, the lips [`ADAPT_LIPS`] taller, their
/// protrusion cut by [`ADAPT_UNROUND`] and a rounded vowel's lips [`ADAPT_WIDEN`] of the way to
/// unrounded width, the larynx [`ADAPT_LARYNX`] up (a shorter tract). Female /i/ at openness 1,
/// transfer function: the jaw +1.5 alone 496 -> 601 Hz, with the tongue 0.3 down 633, the larynx up
/// a little more; /u/ 524 -> 626 by the jaw, the lips unrounded ~700. A guess at how far a singer
/// goes. All of it (tests/sung_register.rs), female, no style: /i/ 496 -> 644 Hz (its reach: 0.92 of
/// f0 at 700 Hz), /u/ 524 -> 667 (0.95); with the classical posture's lowered larynx /i/ reaches only
/// 586 (0.84 at 700). The lips are unrounded little: with protrusion halved and the width 0.4 of the
/// way, /u/'s F2 rose to 1574 and the classical /u/ and /a/ were 40 Hz apart in F2.
const ADAPT_JAW: f64 = 1.5;
/// (three fingers)
const ADAPT_JAW_MAX: f64 = 5.0;
/// What an open vowel's teeth and lips open further above the passaggio (cm), and its lips widen.
const HIGH_MOUTH: f64 = 1.6;
const HIGH_WIDE: f64 = 0.15;
/// And its tongue body back (cm): with the jaw at 5 cm, adult male /a/ is 755 / 1485 Hz so, against 744 /
/// 1541 held forward and 757 / 1521 before the jaw opened.
const HIGH_TONGUE: f64 = 0.2;
const ADAPT_TONGUE: f64 = 0.3;
const ADAPT_LIPS: f64 = 1.0;
/// (a rounded vowel's, whose sung lips are open already)
const ADAPT_ROUND_LIPS: f64 = 0.4;
const ADAPT_UNROUND: f64 = 0.3;
const ADAPT_WIDEN: f64 = 0.15;
const ADAPT_LARYNX: f64 = 0.3;
/// What the opening at full adaptation is assumed to add to F1 (a share of it), for a close or
/// mid vowel; an open vowel (its jaw already open) gets less, in proportion to how open.
const ADAPT_F1_GAIN: f64 = 0.25;
/// The F1 a sung vowel gets from the openness rule's jaw, estimated: this many Hz per cm of jaw
/// opened, for the adult male (scaled by the body's /a/ F1), times how close the vowel is
/// ([`closeness`]). Against the transfer function (openness 1), male: /i/ est. 407, real 421, /e/ 527
/// 521, /o/ 629 670, /a/ 725 757; tests/sung_register.rs holds every body within 12 %.
const OPEN_F1_PER_CM: f64 = 120.0;
/// The same per cm a rounded vowel's lips are opened.
const LIPS_F1_PER_CM: f64 = 60.0;
/// F1's share per cm the larynx is raised from the vowel's own (lowered: below 0). Female /i/ sung,
/// transfer function: +0.6 cm 601 -> 621 Hz.
const F1_PER_LARYNX: f64 = 0.055;
/// The cover at full strength, at the top of the zone: the larynx lower (cm), the lips protruded
/// and narrowed a little, the aperture smaller (a share). Male /a/ sung classical at G#4 and A4,
/// transfer function: F1 691 -> 651 Hz (−5.8 %); pop's open sound 711 -> 718..720 (+1.0..+1.3 %: /a/'s
/// F1 hardly rises in this tract).
const COVER_LARYNX: f64 = 0.35;
const COVER_ROUND: f64 = 0.25;
const COVER_NARROW: f64 = 0.25;
const COVER_APERTURE: f64 = 0.15;
/// An open sound at full strength: the larynx higher (cm), the jaw and lips opened further (cm).
const OPEN_LARYNX: f64 = 0.3;
const OPEN_JAW_ADD: f64 = 0.3;
const OPEN_LIPS_ADD: f64 = 0.3;

/// A vowel's calibrated F1 (the table's, spoken; between presets, blended by the body's weights).
fn table_f1(ipa: &str, body: BodyMix) -> Option<f64> {
    let t = vowel_table();
    let mut f = 0.0;
    for (b, w) in body.weights() {
        if w > 0.0 {
            let v = t.get(b.as_str()).and_then(|m| m.get(ipa)).or_else(|| t.get("male").and_then(|m| m.get(ipa)))?;
            f += w * *v.formants.first()?;
        }
    }
    Some(f)
}

/// 0..1: how close a vowel is, from its spoken F1 against the body's /a/: a vowel whose F1 is
/// under 0.51 of /a/'s is 1, one over 0.66 of it 0 (male: under 370 Hz 1, over 478 Hz 0).
fn closeness(f1: f64, f1_a: f64) -> f64 {
    ((0.66 * f1_a - f1) / (0.15 * f1_a)).clamp(0.0, 1.0)
}

fn tract_scale(body: BodyMix) -> f64 {
    let build = body.traits.clamped();
    build.size * (1.0 + 0.45 * (8.7 / 17.0) * (build.throat - 1.0))
}

/// When a close vowel is sung with the mouth open, the jaw carries
/// the tongue away from the palate. If F1 then falls right on H2,
/// the second harmonic can dominate even a very soft voice. Restore
/// some of the tongue height, leaving room for the lips and jaw to
/// open. Release it before R1 has to follow the fundamental.
fn hold_close_vowel(a: &mut ArticPatch, ipa: &str, body: BodyMix, hz: f64, amount: f64) {
    use crate::math::smoothstep;
    if amount <= 0.0 || !matches!(ipa, "i" | "u") {
        return;
    }
    let Some(first) = table_f1(ipa, body) else { return };
    let ratio = hz * tract_scale(body) / first;
    let weight = amount * smoothstep(0.44, 0.64, ratio) * smoothstep(0.96, 0.75, ratio);
    if weight <= 0.0 { return; }
    let Some(spoken) = vowel_artic(ipa, body) else { return };
    let centre = |patch: &ArticPatch| {
        let jaw = patch.get(ArticKey::Jaw)?;
        Some((jaw, tongue_body_in_head(jaw, patch.get(ArticKey::TbX)?, patch.get(ArticKey::TbY)?)))
    };
    let (Some((jaw, tongue)), Some((_, rest))) = (centre(a), centre(&spoken)) else { return };
    // A rounded /u/ already has a narrow airway at the back. Raising
    // it past the spoken height makes an audible constriction.
    let lift = js_max(0.0, rest.y - tongue.y);
    let lift = if ipa == "i" { lift + js_min(0.10, 0.6 * lift) } else { 0.75 * lift };
    if lift > 0.0 {
        let target = tongue_body_in_jaw(jaw, tongue.x, tongue.y + weight * lift);
        a.set(ArticKey::TbX, target.x);
        a.set(ArticKey::TbY, target.y);
    }
}

/// A small tendency to higher pitch on close vowels. Use it only
/// during note preparation, before the singer corrects the pitch.
/// The 18-cent span is a design value (Petersen's review of intrinsic
/// F0 in singing reports a larger difference for /a/ and /u/).
pub(super) fn vowel_pitch_bias(ipa: &str, body: BodyMix) -> f64 {
    match (table_f1(ipa, body), table_f1("a", body)) {
        (Some(f), Some(a)) => 0.18 * (closeness(f, a) - 0.5),
        _ => 0.0,
    }
}

/// Open the jaw of `a` to `jaw`, the tongue body carried down as `carry` cm of that opening would
/// and held forward (its articulators are in the jaw's frame).
fn open_jaw_to(a: &mut ArticPatch, jaw: f64, carry: f64) {
    if let (Some(j0), Some(x), Some(y)) = (a.get(ArticKey::Jaw), a.get(ArticKey::TbX), a.get(ArticKey::TbY)) {
        if jaw != j0 || carry != 0.0 {
            let (was, carried) = (tongue_body_in_head(j0, x, y), tongue_body_in_head(j0 + carry, x, y));
            let t = tongue_body_in_jaw(jaw, was.x, carried.y);
            a.set(ArticKey::TbX, t.x);
            a.set(ArticKey::TbY, t.y);
        }
    }
    a.set(ArticKey::Jaw, jaw);
}

impl PitchAdapt {
    /// How far into the zone a note at `midi` is (0 below, 1 above; smoothstep across it).
    pub fn zone(&self, midi: f64) -> f64 {
        crate::math::smoothstep(self.centre - 0.5 * self.width, self.centre + 0.5 * self.width, midi)
    }

    /// The F1 (Hz) of `ipa` sung at `openness`, estimated (no transfer function: this runs on the
    /// audio thread): its calibrated spoken F1, moved toward its neighbour's as the vowel is
    /// ([`open_neighbour`]), what the jaw that carries the tongue adds ([`OPEN_F1_PER_CM`]), and
    /// the larynx.
    pub fn estimated_f1(ipa: &str, body: BodyMix, openness: f64, a: &ArticPatch) -> Option<f64> {
        let w = if openness.is_nan() { 0.0 } else { openness.clamp(0.0, 1.0) };
        let (mut f1, f1_a) = (table_f1(ipa, body)?, table_f1("a", body)?);
        let spoken = vowel_artic(ipa, body)?;
        let opened = js_max(0.0, OPEN_JAW * w - spoken.get(ArticKey::Jaw)?);
        // (and a close rounded vowel's lips, off their spoken slit)
        let lips = if is_rounded(ipa) { js_max(0.0, a.get(ArticKey::LipAp)? - spoken.get(ArticKey::LipAp)?) } else { 0.0 };
        f1 += (OPEN_F1_PER_CM * opened + LIPS_F1_PER_CM * lips) * (f1_a / 725.0) * closeness(f1, f1_a);
        if let Some((toward, share)) = open_neighbour(ipa) {
            f1 += js_min(1.0, share * w) * (table_f1(toward, body)? - f1);
        }
        // and the larynx a posture or a cover has moved: lower, a longer tract
        let larynx = match (a.get(ArticKey::Larynx), spoken.get(ArticKey::Larynx)) {
            (Some(x), Some(y)) => x - y,
            _ => 0.0,
        };
        // The tables describe the average build. A custom head scales
        // the entire tract, and the throat changes 45% of its 8.7 cm
        // pharynx (HumanAirway::new). Shorter tracts resonate higher.
        Some(f1 * (1.0 + F1_PER_LARYNX * larynx) / tract_scale(body))
    }

    /// The adaptation on one sung vowel at `hz` (after openness and the posture):
    /// (a) F1 kept at or above f0: when the note comes near the vowel's F1 the mouth opens (jaw,
    ///     lips, the tongue down and held forward, the larynx up) as far as needed and as the tract
    ///     goes, by `amount`. Nothing when f0 is well under F1.
    /// (b) Above the passaggio (by [`PitchAdapt::zone`]), the style's direction by `amount`: a cover
    ///     lowers the larynx and rounds a little (F1 down a few %), an open sound the reverse.
    /// (c) Above it too, an open vowel's mouth opens to three fingers ([`HIGH_MOUTH`]).
    /// `openness` is the one `a` was sung with.
    pub fn apply(&self, a: &mut ArticPatch, ipa: &str, body: BodyMix, openness: f64, hz: f64) {
        let amount = if self.amount.is_nan() { 0.0 } else { self.amount.clamp(0.0, 1.0) };
        if amount <= 0.0 || !(hz > 0.0) {
            return;
        }
        let wide = vowel_artic(ipa, body).and_then(|v| v.get(ArticKey::Jaw)).map_or(0.0, openness_of);
        // (a) how far the mouth has to open for F1 to stay over f0 (0..1)
        let need = Self::estimated_f1(ipa, body, openness, a).map_or(0.0, |f1| {
            let target = ADAPT_TARGET * hz;
            if target <= f1 {
                return 0.0;
            }
            ((target - f1) / (ADAPT_F1_GAIN * (1.0 - 0.8 * wide) * f1)).clamp(0.0, 1.0)
        });
        // (b) the style's sound above the zone; a cover gives way to (a) where F1 has to rise (a
        // soprano's top tunes F1 rather than darkens: covered there, /i/'s F1 stayed 0.81 of f0 at 700 Hz)
        let mut c = clamp(self.cover, -1.0, 1.0) * self.zone(crate::math::hz_to_midi(hz)) * amount;
        if c > 0.0 {
            c *= 1.0 - need;
        }
        if c > 0.0 {
            if let Some(l) = a.get(ArticKey::Larynx) {
                a.set(ArticKey::Larynx, l - COVER_LARYNX * c);
            }
            if let Some(p) = a.get(ArticKey::LipProt) {
                a.set(ArticKey::LipProt, p + COVER_ROUND * c);
            }
            if let Some(w) = a.get(ArticKey::LipWidth) {
                a.set(ArticKey::LipWidth, js_max(0.0, w - COVER_NARROW * c));
            }
            if let Some(l) = a.get(ArticKey::LipAp) {
                a.set(ArticKey::LipAp, l * (1.0 - COVER_APERTURE * c));
            }
        } else if c < 0.0 {
            let o = -c;
            if let Some(l) = a.get(ArticKey::Larynx) {
                a.set(ArticKey::Larynx, l + OPEN_LARYNX * o);
            }
            if let Some(j) = a.get(ArticKey::Jaw) {
                open_jaw_to(a, js_min(ADAPT_JAW_MAX, j + OPEN_JAW_ADD * o), OPEN_JAW_ADD * o * (1.0 - wide));
            }
            if let Some(l) = a.get(ArticKey::LipAp) {
                a.set(ArticKey::LipAp, l + OPEN_LIPS_ADD * o);
            }
        }
        // (c) an open vowel sung open (not a spoken one) opens to three fingers
        let w = if openness.is_nan() { 0.0 } else { openness.clamp(0.0, 1.0) };
        if self.cover > 0.0 && w > 0.0 {
            hold_close_vowel(a, ipa, body, hz, amount * (1.0 - need));
        }
        let high = wide * w * self.zone(crate::math::hz_to_midi(hz)) * amount;
        if let (Some(j), Some(l), Some(lw), true) = (a.get(ArticKey::Jaw), a.get(ArticKey::LipAp), a.get(ArticKey::LipWidth), high > 0.0) {
            open_jaw_to(a, js_max(j, js_min(ADAPT_JAW_MAX, j + HIGH_MOUTH * high)), 0.0);
            if let Some(x) = a.get(ArticKey::TbX) {
                a.set(ArticKey::TbX, x - HIGH_TONGUE * high);
            }
            a.set(ArticKey::LipAp, l + HIGH_MOUTH * high);
            a.set(ArticKey::LipWidth, lw + HIGH_WIDE * high);
        }
        let o = need * amount;
        if o <= 0.0 {
            return;
        }
        if let Some(j) = a.get(ArticKey::Jaw) {
            let to = js_max(j, js_min(ADAPT_JAW_MAX, j + ADAPT_JAW * o));
            open_jaw_to(a, to, ADAPT_JAW * o * (1.0 - wide));
            if let (Some(x), Some(y)) = (a.get(ArticKey::TbX), a.get(ArticKey::TbY)) {
                // and a little further down in the head, held forward
                let h = tongue_body_in_head(to, x, y);
                let t = tongue_body_in_jaw(to, h.x, h.y - ADAPT_TONGUE * o);
                a.set(ArticKey::TbX, t.x);
                a.set(ArticKey::TbY, t.y);
            }
        }
        if let Some(l) = a.get(ArticKey::LipAp) {
            a.set(ArticKey::LipAp, l + if is_rounded(ipa) { ADAPT_ROUND_LIPS } else { ADAPT_LIPS } * o);
        }
        if let Some(p) = a.get(ArticKey::LipProt) {
            a.set(ArticKey::LipProt, p * (1.0 - ADAPT_UNROUND * o));
        }
        if let Some(w) = a.get(ArticKey::LipWidth) {
            // a rounded vowel's lips widen toward an unrounded vowel's; a spread one's are left
            if w < UNSPREAD_FROM {
                a.set(ArticKey::LipWidth, w + (UNSPREAD_FROM - w) * ADAPT_WIDEN * o);
            }
        }
        if let Some(l) = a.get(ArticKey::Larynx) {
            a.set(ArticKey::Larynx, l + ADAPT_LARYNX * o);
        }
    }
}

/// Strength of the posture's velum gesture: the velum blends bounded (`base + min(1, w/2)·(value −
/// base)`), so a port set on the vowel's own gesture (strength 1) reached only half of it.
const POSTURE_VELUM_STRENGTH: f64 = 4.0;

/// JS truthiness of an optional number (`if (s.f0)`: 0 and NaN are false).
#[inline]
pub(crate) fn truthy(x: Option<f64>) -> bool {
    matches!(x, Some(v) if v != 0.0 && !v.is_nan())
}

/// `Partial<HumanArtic>` as gesture targets
#[inline]
pub(crate) fn artic_targets(p: &ArticPatch) -> Targets {
    let mut t = Targets::default();
    for (k, x) in p.iter() {
        t.set(k, x);
    }
    t
}

#[inline]
fn one(k: impl Into<ControlKey>, x: f64) -> Targets {
    Targets::default().with(k, x)
}

/// A planner segment: the input segment plus what the planner attaches to it.
/// Segments [`plan_timed`] handles without allocating (a live note has at most 19: a legato
/// triphthong's off-glide and 8 coda consonants, 8 onset consonants, an on-glide and the vowel).
pub const INLINE_SEGMENTS: usize = 24;

/// A segment whose duration is settled: what [`plan_timed`] plans from. The marks are
/// [`Segment`]'s.
#[derive(Clone, Copy, Debug, Default)]
pub struct TimedSegment<'a> {
    pub ipa: &'a str,
    /// duration (s), before the speaking rate
    pub dur: f64,
    pub stress: Option<u8>,
    pub f0: Option<f64>,
    pub aspirated: Option<bool>,
    pub vot: Option<f64>,
    pub short_ramp: Option<bool>,
    pub abduction_scale: Option<f64>,
    pub nasalized: Option<bool>,
    pub palatalized: Option<bool>,
    pub breathy: Option<bool>,
    pub devoiced: Option<bool>,
    pub tone: Option<f64>,
    pub lateral_release: bool,
    pub glide: Option<f64>,
}

/// What [`plan_timed`] returns besides the gestures.
#[derive(Clone, Copy, Debug)]
pub struct Timing {
    /// end of the last segment (s)
    pub end: f64,
    /// start and end of the last segment (s)
    pub last: (f64, f64),
}

struct Seg<'a> {
    ipa: &'a str,
    dur: f64,
    stress: Option<u8>,
    f0: Option<f64>,
    def: Option<PhonemeDef>,
    vowel: Option<ArticPatch>,
    glide_from: bool,
    aspirated: Option<bool>,
    vot: Option<f64>,
    short_ramp: Option<bool>,
    abduction_scale: Option<f64>,
    nasalized: Option<bool>,
    palatalized: Option<bool>,
    breathy: Option<bool>,
    devoiced: Option<bool>,
    tone: Option<f64>,
    lateral_release: bool,
    /// a glide off the vowel before it, reached over this long (s): see `Segment::glide`
    glide: Option<f64>,
}

/// glottal abduction of breathy voice: /ɦ/'s, a gap the folds still vibrate across
const BREATHY_ABDUCTION: f64 = 0.1;
/// ... and of a devoiced vowel: a voiceless fricative's
const DEVOICED_ABDUCTION: f64 = 0.3;
/// Where in a short sung stop the folds start to part (0..1 of its length).
const SUNG_FOLDS_PART: f64 = 0.55;
/// How far into its sound a tone is reached (s): the pitch of speech arrives late, a peak near the end of its mora.
const TONE_LATE: f64 = 0.04;
/// how long past its release a breathy-voiced stop's folds stay apart (s), at most to the end of
/// the next segment
const BREATHY_RELEASE: f64 = 0.08;

/// A trill's strikes, `TRILL_HZ` a second: the share of each cycle spent at the place, the
/// ramps (s), the articulator speed, and how far (cm) the tongue is pulled back between strikes.
/// The tongue is too slow (13 Hz) to strike 26 times a second and reopen: at 26 Hz it hovered
/// near the ridge with the voicing all but gone; and above speed 6 it overshot and bounced.
const TRILL_HZ: f64 = 20.0;
const TRILL_STRIKE: f64 = 0.45;
const TRILL_RAMP: f64 = 0.004;
const TRILL_SPEED: f64 = 3.5;
const TRILL_OPEN: f64 = 1.6;

/// where a trill's articulator is pulled back to between strikes: away from the place by
/// `TRILL_OPEN` (cm) for the tongue, by an open lip gap for the lips
fn trill_open(closed: &ArticPatch) -> ArticPatch {
    let mut open = ArticPatch::default();
    for (k, v) in closed.iter() {
        match k {
            ArticKey::TtY | ArticKey::TbY => {
                open.set(k, v - TRILL_OPEN);
            }
            ArticKey::LipAp => {
                open.set(k, v + 0.4);
            }
            _ => {}
        }
    }
    open
}

/// velum port area (cm²) of a nasalized vowel, and the ramps of its lowering and raising (s)
const NASAL_VOWEL_PORT: f64 = 0.3;
const NASAL_VOWEL_RAMP: f64 = 0.04;

#[derive(Clone, Copy)]
struct Span {
    t0: f64,
    t1: f64,
}

/// Whether this stop starts a word/component onset or a stressed syllable's onset.
fn english_stop_aspirates(input: &[Segment], i: usize, body: BodyMix) -> bool {
    let word_initial = i == 0 || input[i].component_start
        || input[i - 1].word_end == Some(true) || input[i - 1].ipa == "_";
    for j in i + 1..input.len() {
        let next = &input[j];
        if input[j - 1].word_end == Some(true) || next.component_start || next.ipa == "_" {
            break;
        }
        if is_vowel(&next.ipa, body) {
            let after_onset_s = !word_initial && input[i - 1].ipa == "s"
                && is_english_onset(&input[i - 1..j]);
            return (word_initial || next.stress.unwrap_or(0) > 0) && !after_onset_s;
        }
        // Longer English onsets extend legal shorter clusters.
        if !is_english_onset(&input[i..=j]) {
            break;
        }
    }
    false
}

pub fn plan_utterance(input: &[Segment], o: &PlanOptions) -> Plan {
    let body = o.body;
    let english_speech = o.english_speech && o.sung != Some(true) && o.open_end != Some(true);
    // durations by the Klatt rules, on whole segments (diphthongs before they are split)
    let durs = speech_durations(input, |s| {
        if is_vowel(&s.ipa, body) {
            return SegInfo { vowel: true, ..Default::default() };
        }
        let d = phoneme(&s.ipa, body);
        SegInfo { vowel: false, manner: d.map(|d| d.manner), voiced: Some(d.is_some_and(|d| d.voicing == Voicing::Voiced)), dur: d.map(|d| d.dur), aspirated: s.aspirated, vot: s.vot }
    }, english_speech, o.lang);
    let timed = input.iter().zip(&durs).enumerate().map(|(i, (s, d))| {
        // Resolve English's contextual default before expanding diphthongs. Timed singing
        // and live notes keep their existing release rule, as do front ends with their own timing.
        let aspirated = s.aspirated.or_else(|| {
            if !english_speech || s.vot.is_some() {
                return None;
            }
            let stop = phoneme(&s.ipa, body).is_some_and(|p| p.manner == Manner::Stop && p.voicing == Voicing::Voiceless);
            stop.then(|| english_stop_aspirates(input, i, body))
        });
        TimedSegment {
            ipa: &s.ipa,
            dur: *d,
            stress: s.stress,
            f0: s.f0,
            aspirated,
            vot: s.vot,
            short_ramp: s.short_ramp,
            abduction_scale: s.abduction_scale,
            nasalized: s.nasalized,
            palatalized: s.palatalized,
            breathy: s.breathy,
            devoiced: s.devoiced,
            tone: s.tone,
            lateral_release: s.lateral_release,
            glide: s.glide,
        }
    });
    let mut gestures = Vec::new();
    let mut segments = Vec::with_capacity(input.len());
    let timing = plan_timed(timed, o, &mut gestures, Some(&mut segments));
    Plan { gestures, segments, end: timing.end }
}

/// [`plan_utterance`] after the durations are known: appends the gestures to `gestures` and, if
/// given, the timeline to `planned` (which allocates, for its strings).
pub fn plan_timed<'a>(input: impl Iterator<Item = TimedSegment<'a>>, o: &PlanOptions, gestures: &mut Vec<Gesture>, mut planned: Option<&mut Vec<PlannedSegment>>) -> Timing {
    let rate = o.rate.unwrap_or(1.0);
    let body = o.body;
    // what this call adds, for the speaking rate's shortening below
    let first_gesture = gestures.len();
    // expand diphthongs into two vowel targets sharing the duration
    let mut segs: SmallVec<[Seg; INLINE_SEGMENTS]> = SmallVec::new();
    for s in input {
        if let Some(parts) = expand(s.ipa) {
            let base = s.dur;
            // shares of the duration: a falling diphthong 55/45, a rising one 30/70, a triphthong 25/45/30
            let shares: &[f64] = match (parts.len(), is_rising(s.ipa)) {
                (2, false) => &[0.55, 0.45],
                (2, true) => &[0.3, 0.7],
                (3, _) => &[0.25, 0.45, 0.3],
                _ => &[1.0],
            };
            for (i, p) in parts.iter().enumerate() {
                let dur = base * shares.get(i).copied().unwrap_or(1.0);
                segs.push(Seg { ipa: p, dur, stress: s.stress, f0: s.f0, def: None, vowel: None, glide_from: i > 0, aspirated: None, vot: None, short_ramp: None, abduction_scale: None, nasalized: s.nasalized, palatalized: None, breathy: s.breathy, devoiced: s.devoiced, tone: s.tone, lateral_release: false, glide: None });
            }
        } else {
            segs.push(Seg { ipa: s.ipa, dur: s.dur, stress: s.stress, f0: s.f0, def: None, vowel: None, glide_from: false, aspirated: s.aspirated, vot: s.vot, short_ramp: s.short_ramp, abduction_scale: s.abduction_scale, nasalized: s.nasalized, palatalized: s.palatalized, breathy: s.breathy, devoiced: s.devoiced, tone: s.tone, lateral_release: s.lateral_release, glide: s.glide });
        }
    }
    for s in segs.iter_mut() {
        let mut v = match o.openness {
            Some(w) if w > 0.0 => sung_vowel_artic(s.ipa, body, w),
            _ => vowel_artic(s.ipa, body),
        };
        if let (Some(a), Some(p)) = (v.as_mut(), o.posture.as_ref()) {
            p.apply(a);
        }
        if let (Some(a), Some(p), Some(hz)) = (v.as_mut(), o.pitch_adapt.as_ref(), s.f0) {
            p.apply(a, s.ipa, body, o.openness.unwrap_or(0.0), hz);
        }
        if v.is_some() {
            s.vowel = v;
        } else {
            s.def = phoneme(s.ipa, body);
        }
    }
    for i in 0..segs.len() {
        // (a pause: the utterance's start, or an explicit one, the `_` of IPA's `|` or a comma)
        let after_pause_or_obstruent = i == 0 || segs[i - 1].ipa == "_" || segs[i - 1].def.is_some_and(|d| matches!(d.manner, Manner::Stop | Manner::Affricate | Manner::Fricative));
        if segs[i].ipa == "ð" && after_pause_or_obstruent {
            // /ð/ after a pause, a stop, an affricate or a fricative is a silent dental closure and a
            // weak burst (Zhao 2010; the TSP speakers, hill-climb log, experiment 24). Its span stays Klatt's.
            let d = segs[i].def.as_mut().unwrap();
            d.manner = Manner::Stop;
            d.targets = dental_closure();
        } else if o.sung == Some(true) && segs[i].ipa == "d" && segs[i].short_ramp == Some(true)
            && i > 0 && segs[i - 1].vowel.is_some()
        {
            // Japanese まど vs まろ. The stop contacts the back of the
            // teeth, in front of the tap (NINJAL, Q&A 246). Keep its
            // alveolar tongue body, voicing and release time. Simply
            // holding the old closure longer costs voicing.
            segs[i].def.as_mut().unwrap().targets = dental_closure();
        }
    }
    let mut t = o.t0 + 0.06; // breath onset lead
    let mut times: SmallVec<[Span; INLINE_SEGMENTS]> = SmallVec::new();
    for s in &segs {
        let d = s.dur / rate;
        times.push(Span { t0: t, t1: t + d });
        t += d;
    }
    let end = t;
    // ---- vowel gestures: overlap neighbours so the tongue travels vowel-to-vowel
    let v_idx: SmallVec<[usize; INLINE_SEGMENTS]> = segs.iter().enumerate().filter(|(_, s)| s.vowel.is_some()).map(|(i, _)| i).collect();
    for (n, &i) in v_idx.iter().enumerate() {
        let prev = if n > 0 { times[v_idx[n - 1]].t1 } else { times[i].t0 - 0.08 };
        let next = if n < v_idx.len() - 1 { times[v_idx[n + 1]].t0 } else { times[i].t1 + 0.08 };
        // vowel-to-vowel through the consonant (Öhman): the previous vowel lets go early in the gap
        // and the next one's target ramps in over most of it, so the tongue body is already near
        // the next vowel at the release and the transitions carry the consonant's place
        let mut r_in = js_max(0.03, 0.75 * (times[i].t0 - prev)) + 0.01;
        let mut r_out = js_max(0.03, 0.4 * (next - times[i].t1)) + 0.01;
        // a glide off the vowel right before it (`Segment::glide`): it comes in over its given time
        // and that vowel lets go over the glide's own length, so the tongue is on its way from the
        // start of the one ramp to the end of the other and holds neither target in between
        if let Some(g) = segs[i].glide.filter(|_| i > 0 && segs[i - 1].vowel.is_some()) {
            r_in = js_max(0.01, g);
        }
        if i + 1 < segs.len() && segs[i + 1].vowel.is_some() && segs[i + 1].glide.is_some() {
            r_out = js_max(0.01, times[i + 1].t1 - times[i + 1].t0);
        }
        let mut vowel = Gesture::new(times[i].t0, times[i].t1, r_in, r_out, 1.0, artic_targets(segs[i].vowel.as_ref().unwrap())).label(segs[i].ipa);
        if let Some(p) = o.posture {
            vowel.ring_base = p.ring_base;
        }
        gestures.push(vowel);
    }
    // utterance-initial/final consonants: lend them the nearest vowel's body posture
    // ---- consonant gestures
    for (i, s) in segs.iter().enumerate() {
        let Span { t0, t1 } = times[i];
        let dur = t1 - t0;
        if let Some(planned) = planned.as_deref_mut() {
            planned.push(PlannedSegment {
                ipa: s.ipa.to_string(),
                t0,
                t1,
                stress: if s.vowel.is_some() { Some(s.stress.unwrap_or(0)) } else { None },
                kind: if s.vowel.is_some() { "vowel".to_string() } else { s.def.map_or("?", |d| d.manner.as_str()).to_string() },
            });
        }
        if s.vowel.is_some() && !s.glide_from {
            // what a vowel's marks hold for the whole vowel, through a diphthong's glide
            let end = times[(i + 1..segs.len()).take_while(|&j| segs[j].glide_from).last().unwrap_or(i)].t1;
            if s.nasalized == Some(true) {
                // nasalized: the velum is down
                gestures.push(Gesture::new(t0, end, NASAL_VOWEL_RAMP, NASAL_VOWEL_RAMP, 4.0, one(ArticKey::Velum, NASAL_VOWEL_PORT)).label("velum"));
            } else if let Some(port) = o.posture.map(|p| p.velum).filter(|&p| p > 0.0) {
                // a sung posture's faintly open velum, on the vowel only (a stop needs it shut)
                gestures.push(Gesture::new(t0, end, NASAL_VOWEL_RAMP, NASAL_VOWEL_RAMP, POSTURE_VELUM_STRENGTH, one(ArticKey::Velum, port)).label("velum"));
            }
            if s.breathy == Some(true) {
                // breathy: the folds part-open, as for /ɦ/
                gestures.push(Gesture::new(t0, end, 0.03, 0.03, 5.0, one(ControlKey::ABDUCTION, BREATHY_ABDUCTION)).label("breathy"));
            }
            if s.devoiced == Some(true) {
                // whispered: the folds as far apart as for the voiceless sounds around it, and as soon
                gestures.push(Gesture::new(t0 - 0.015, end + 0.005, 0.03, 0.03, 6.0, one(ControlKey::ABDUCTION, DEVOICED_ABDUCTION)).label("voiceless"));
            }
        }
        let Some(def) = s.def.as_ref() else { continue };
        let next_vowel = i < segs.len() - 1 && segs[i + 1].vowel.is_some();
        let prev_seg = if i > 0 { Some(&segs[i - 1]) } else { None };
        let mut add_oral = |tg: &ArticPatch, a: f64, b: f64, speed: f64, label: &str| oral_gestures_into(def, tg, a, b, speed, label, gestures);
        match def.manner {
            // a stop that closes behind another stop's closure, its articulator already placed by
            // the segment before that (the tip raised for /ɹ/ in "sharp tree"), reaches contact
            // sooner than from a vowel: with the usual lead it sealed ~20 ms before the front
            // closure opened, and the tongue then pumped the air shut between the two closures
            // The delay leaves the closure 30 ms before its release (its 10 ms minimum hold and
            // its ~20 ms early release), so a short sung stop isn't pushed past its own end.
            Manner::Stop if pre_placed_behind_closure(&segs, i) => add_oral(&def.targets, t0 + js_min(PLACED_CLOSURE_DELAY, js_max(0.0, dur - 0.03)), t1, 1.55, def.ipa),
            Manner::Stop => {
                let mut delay = stop_closure_delay(def.place, prev_seg);
                // On a linked Japanese た the folds are already parting
                // while the tip is still approaching the teeth. Start the
                // tip 10 ms earlier after a vowel to close off that jet.
                // Keep the release, aspiration and short-note limit.
                if o.sung == Some(true) && s.short_ramp == Some(true) && def.ipa == "t̪" && prev_seg.is_some_and(|p| p.vowel.is_some()) {
                    delay = 0.009;
                }
                add_oral(&def.targets, t0 + js_min(delay, js_max(0.0, dur - 0.03)), t1, 1.55, def.ipa);
            }
            Manner::Nasal => add_oral(&def.targets, t0 + js_min(nasal_closure_delay(def.place), js_max(0.0, dur - 0.03)), t1, 1.55, def.ipa),
            // a light one (`short_ramp`): the tip strikes later, lets go sooner and moves less fast, so it brushes the
            // ridge instead of resting on it for 35 ms
            Manner::Tap if s.short_ramp == Some(true) => add_oral(&def.targets, t0 + 0.008, t1 - 0.004, LIGHT_TAP_SPEED, def.ipa),
            Manner::Tap => add_oral(&def.targets, t0, t1, 2.8, def.ipa),
            Manner::Trill => {
                // driven trill: the articulator strikes the place and is pulled back between
                // strikes, so the voice carries on through it. Each strike is its own short gesture
                // with tight ramps: with a stop's 30 ms ramp-in and 18 ms ramp-out the strikes
                // overlapped into one held near-closure and the voice stopped for ~90 ms (Spanish
                // "perro" sounded wrong; tests/trill.rs)
                let n = js_max(2.0, js_round(dur * TRILL_HZ));
                let mut k = 0.0;
                while k < n {
                    let a = t0 + (k / n) * dur;
                    let b = a + TRILL_STRIKE * dur / n;
                    gestures.push(Gesture::new(a, b, TRILL_RAMP, TRILL_RAMP, 40.0, artic_targets(&def.targets)).speed(TRILL_SPEED).release_hold(TRILL_RAMP).label(def.ipa));
                    if k + 1.0 < n {
                        gestures.push(Gesture::new(b + 2.0 * TRILL_RAMP, a + dur / n - TRILL_RAMP, TRILL_RAMP, TRILL_RAMP, 40.0, artic_targets(&trill_open(&def.targets))).speed(TRILL_SPEED).label(def.ipa));
                    }
                    k += 1.0;
                }
            }
            Manner::Affricate => {
                let split = t0 + dur * AFFRICATE_CLOSURE;
                add_oral(&def.targets, t0, split, 2.0, def.ipa);
                // the release is the fricative's own gesture, not a contact release's: it takes
                // the fricative's articulators (the jaw too) and holds to the span's end, where
                // the folds have closed (below). Its 8 ms lead hands over from the closure. A span
                // squeezed under 33 ms (a fast sung note) starts it with the span, not before.
                if let Some(mut rel) = def.release.and_then(|r| phoneme(r, body)) {
                    // In /tʃo/ the jaw closes for /ʃ/ while the tongue is already aiming for /o/.
                    // Carrying that back vowel up with the jaw makes the dorsum narrower than the
                    // tip and cuts off the jet at the teeth. Keep the vowel's head-frame aim as a
                    // secondary target until the jaw opens again (affricates.rs, /antʃo/).
                    if rel.ipa == "ʃ" && let Some(v) = segs.get(i + 1).filter(|s| s.ipa == "o").and_then(|s| s.vowel.as_ref()) {
                        use ArticKey::{Jaw, TbX, TbY};
                        if let (Some(jaw), Some(j), Some(x), Some(y)) = (rel.targets.get(Jaw), v.get(Jaw), v.get(TbX), v.get(TbY)) {
                            let h = tongue_body_in_head(j, x, y);
                            let t = tongue_body_in_jaw(jaw, h.x, h.y);
                            rel.targets.set(TbX, t.x).set(TbY, t.y);
                        }
                    }
                    oral_gestures_into(&rel, &rel.targets, js_max(t0, split - 0.015), t1, 1.4, def.ipa, gestures);
                }
            }
            // Japanese [ɣ] between vowels. With the usual velar's weak front/back
            // aim, いぎ left 1.4 cm² open and おご nearly stopped voicing. Give
            // the dorsum four times a vowel's weight on this axis, still a tenth
            // of the jaw and height. Release those two 8 ms early to match their
            // lead and let the vowel come through on time.
            Manner::Fricative if s.short_ramp == Some(true) && def.ipa == "ɣ" && o.sung == Some(true) => {
                let first = gestures.len();
                oral_gestures_into(def, &def.targets, t0, t1, 1.3, def.ipa, gestures);
                for g in &mut gestures[first..] {
                    if g.targets.has(ArticKey::TbX) {
                        g.strength = 4.0;
                    } else if g.targets.has(ArticKey::TbY) {
                        g.t1 = js_max(t0 + 0.01, t1 - 0.008);
                    }
                }
            }
            // In つぶ the two う ran together. From rounded lips a brief
            // contact separates them, without a stop's glottal gesture.
            // From an open vowel the lips need the full approach instead.
            Manner::Fricative if s.short_ramp == Some(true) && def.ipa == "β" && o.sung == Some(true)
                && prev_seg.is_some_and(|v| v.vowel.is_some() && is_rounded(v.ipa)) => {
                use crate::math::smoothstep;
                // Leave 18 ms to approach and 17 ms to release. Ease back
                // on compressed notes and towards the full /b/ span (56 ms)
                // at low Natural, so a longer span cannot prolong the seal.
                let touch = smoothstep(0.035, 0.042, dur) * smoothstep(0.056, 0.045, dur);
                // Shorten the hold before driving the lips together. Moving
                // both linearly sealed うぶ for 23 ms at Natural 0.6.
                let timing = js_min(1.0, 2.0 * touch);
                let first = gestures.len();
                oral_gestures_into(def, &def.targets, t0, t1, 1.3 + 1.2 * timing, def.ipa, gestures);
                for g in &mut gestures[first..] {
                    if let Some(ap) = g.targets.get(ArticKey::LipAp) {
                        g.targets.set(ArticKey::LipAp, ap - 0.12 * touch);
                        g.t0 += (0.026 + js_max(0.0, dur - 0.045)) * timing;
                        g.t1 -= 0.017 * timing;
                        g.ramp_in -= 0.015 * timing;
                        g.ramp_out -= 0.008 * timing;
                    }
                }
            }
            Manner::Fricative | Manner::Approximant | Manner::Lateral => add_oral(&def.targets, t0, t1, 1.3, def.ipa),
            Manner::Glottal | Manner::Vowel => {}
        }
        // a consonant is made from a mouth no more open than a spoken /a/'s: left at a sung one's, /m/ and
        // /t/ were made with the teeth 2.7 cm apart, and /s/ with its lips so was 2 dB louder
        if o.openness.is_some_and(|w| w > 0.0) && !matches!(def.manner, Manner::Glottal | Manner::Vowel) {
            let around = |k: ArticKey| [i.checked_sub(1), Some(i + 1)].into_iter().flatten().filter_map(|n| segs.get(n)?.vowel.as_ref()?.get(k)).fold(0.0, js_max);
            let mut mouth = Targets::default();
            for (k, most) in CONSONANT_MOUTH {
                if def.targets.get(k).is_none() && around(k) > most {
                    mouth.set(k, most);
                }
            }
            if mouth != Targets::default() {
                gestures.push(Gesture::new(t0, js_max(t0 + 0.01, t1 - 0.02), 0.03, 0.03, 8.0, mouth).speed(1.3).label("mouth"));
            }
        }
        // /l/ keeps its side channel open after its segment ends. An alveolar stop closes
        // the tongue tip, but without releasing that lateral gesture /lt/ and /ld/ stay audible
        // as a lateral and the stop can disappear (Speak reports: "alto" → "allo", "caldo" → "calo").
        if def.manner == Manner::Stop && s.lateral_release {
            gestures.push(Gesture::new(t0 - 0.07, t1 - 0.02, 0.04, 0.018, 125.0, one(ArticKey::Lateral, 0.0)).label("lateral release"));
        }
        // nasality: the velum lowers in anticipation (into the preceding vowel, as in English). The
        // port opens about 37 ms before the span and seals about 29 ms after it, as its lag isn't
        // compensated. 0.45 cm² is ample for the murmur. Before a voiced stop it seals about 44 ms
        // after: the velum's offset is later than before a voiceless one (Beddor 2007), and the
        // speakers' murmur before /d b g/ falls 10-20 ms later than one sealed at 29 (hill-climb log,
        // experiments 25 and 26).
        if def.nasal == Some(true) {
            let before_voiced_stop = segs.get(i + 1).and_then(|n| n.def.as_ref()).is_some_and(|d| d.manner == Manner::Stop && d.voicing == Voicing::Voiced);
            let seal = if before_voiced_stop { t1 - 0.005 } else { t1 - 0.02 };
            gestures.push(Gesture::new(t0 - 0.02, seal, 0.05, 0.03, 4.0, one(ArticKey::Velum, 0.45)).label("velum"));
        }
        // phonation
        let k2 = 1.0; // abduction is body-scaled in the voice
        let spread = clamp(s.abduction_scale.unwrap_or(1.0), 0.0, 1.0);
        let mut voiced_again = t1; // when the folds are back, after an aspirated release
        if def.glottal == Some(Glottal::Open) {
            // the folds close 10 ms before the span's end: with the lungs' port fixed, /h/ is 4-5 dB louder and MFA
            // reads it about that much longer than the speakers' (hill-climb log, experiment 32)
            gestures.push(Gesture::new(t0 - 0.01, t1 - 0.01, 0.03, 0.035, 5.0, one(ControlKey::ABDUCTION, 0.33 * k2)).label("h"));
        } else if def.glottal == Some(Glottal::Breathy) {
            gestures.push(Gesture::new(t0, t1, 0.03, 0.03, 5.0, one(ControlKey::ABDUCTION, 0.1 * k2)).label("ɦ"));
        } else if def.glottal == Some(Glottal::Stop) {
            gestures.push(Gesture::new(t0, t1, 0.012, 0.015, 8.0, one(ControlKey::CLOSURE, 1.0)).label("ʔ"));
        } else if def.voicing == Voicing::Voiceless {
            if def.manner == Manner::Affricate && s.aspirated.is_none() && s.vot.is_none() {
                // apart from the closure on, and together again as the frication ends: in an
                // affricate the frication is the voice onset time, with no [h] after it, and the
                // vowel keeps its planned length. A front end that sets `aspirated` or `vot`
                // (Mandarin's aspirated affricates) gets the stop's gesture below instead.
                let g = affricate_folds(t0 + 0.15 * dur, t1).label("aspiration");
                voiced_again = g.end();
                gestures.push(g);
            } else if def.manner == Manner::Stop || def.manner == Manner::Affricate {
                // as the front end or speech planner says; the remaining default is aspiration
                // before a vowel except after /s/
                let aspirated = s.aspirated.unwrap_or_else(|| next_vowel && !prev_seg.is_some_and(|p| p.ipa == "s"));
                // the folds stay apart past the release by 40% of the default 50 ms (the ramps
                // make up the rest of the aspiration); a front end's longer or shorter `vot` moves
                // that by the whole difference, so the voice onset time it asks for is what it gets
                let ramp_vot = 0.6 * DEFAULT_VOT; // 30 ms accounted for by the 45 ms default ramp-out
                let past = match (aspirated, s.vot) {
                    (true, None) => DEFAULT_VOT / rate * 0.4, // as before, to the bit
                    (true, Some(v)) => js_max(0.0, 0.4 * DEFAULT_VOT + v - DEFAULT_VOT) / rate,
                    (false, _) => 0.012 * 0.4,
                };
                // Only when a front end explicitly opts in (`short_ramp: Some(true)`), a short VOT
                // (< 30 ms) also tightens the glottal closing ramp so the folds open early during
                // closure (0.36, no [d] bleed) and snap shut on release without an English [tʰ]
                // breathy tail. Other front ends (including Mandarin's compressed fast-song VOT)
                // keep the standard 45 ms ramp.
                let (open_frac, ramp_out) = match (aspirated, s.short_ramp == Some(true), s.vot) {
                    // sung, not until the tongue has shut: parted at 0.1 they blew through the closing
                    // tongue, and た had an [s] before it, as loud at 3 kHz as the vowel
                    (true, true, Some(v)) if v < ramp_vot => (if o.sung == Some(true) { SUNG_FOLDS_PART } else { 0.10 }, js_max(0.010, 0.045 * (v / ramp_vot))),
                    (true, _, _) => (0.25, 0.045),
                    (false, _, _) => (0.25, 0.02),
                };
                let g = Gesture::new(t0 + open_frac * dur, t1 + past, 0.035, ramp_out, 6.0, one(ControlKey::ABDUCTION, spread * if aspirated { 0.36 } else { 0.22 })).label("aspiration");
                voiced_again = g.end();
                gestures.push(g);
            } else {
                gestures.push(Gesture::new(t0 - 0.015, t1 + 0.005, 0.03, 0.03, 6.0, one(ControlKey::ABDUCTION, 0.3 * spread)).label("voiceless"));
            }
        } else if def.ipa == "ð" && def.manner == Manner::Stop {
            // apart behind the closure, so it is silent and the voice follows the release by 15-20 ms
            // as the speakers' does. The opening is /v z/'s constant, not a measured one (experiment 24)
            gestures.push(Gesture::new(t0 - 0.015, t1, 0.03, 0.03, 6.0, one(ControlKey::ABDUCTION, VOICED_FRICATIVE_OPENING)).label("stop-like ð"));
        } else if def.manner == Manner::Fricative {
            // the folds start to part when a voiceless fricative's do, and close as the constriction
            // opens (about 20 ms after t1, for both)
            let after_nasal = prev_seg.and_then(|p| p.def.as_ref()).is_some_and(|d| d.manner == Manner::Nasal);
            let opening = if def.ipa == "ð" && after_nasal { DH_OPENING } else { VOICED_FRICATIVE_OPENING };
            gestures.push(Gesture::new(t0 - 0.015, t1, 0.03, 0.03, 3.0, one(ControlKey::ABDUCTION, opening)).label(VOICED_FRICATION_LABEL));
        } else if def.manner == Manner::Affricate {
            // the speakers' /dʒ/ differs from their /tʃ/ at its ends, not its frication: voice carries into
            // the closure and fades there, and the frication is as loud and as voiceless as /tʃ/'s
            // (hill-climb log, experiment 29). So the same folds, parted only for the release.
            gestures.push(affricate_folds(t0 + dur * AFFRICATE_CLOSURE, t1).label("voiced affricate"));
        }
        // a breathy-voiced release (Hindi bʱ): the folds part as the closure lets go and stay
        // apart into the start of the vowel
        if s.breathy == Some(true) && def.voicing == Voicing::Voiced && matches!(def.manner, Manner::Stop | Manner::Affricate) {
            let until = js_min(t1 + BREATHY_RELEASE, times.get(i + 1).map_or(f64::MAX, |n| n.t1));
            gestures.push(Gesture::new(t1 - 0.02, until, 0.03, 0.03, 5.0, one(ControlKey::ABDUCTION, BREATHY_ABDUCTION)).label("breathy"));
        }
        // palatalization: the tongue body goes toward /j/ under the consonant, stays there until the
        // voice returns, and lets go into the vowel, so the release carries the [j]-like transition
        if s.palatalized == Some(true) {
            if let Some(tg) = palatal_body(def, body) {
                gestures.push(Gesture::new(t0, voiced_again, PALATAL_RAMP, PALATAL_RAMP, PALATAL_STRENGTH, artic_targets(&tg)).label("palatalized"));
            }
        }
    }
    let open_end = o.open_end == Some(true);
    let sung = o.sung == Some(true);
    // ---- breath: on through the utterance. A sung phrase's onset is planned (its first vowel
    // lands on the beat), so a singer times the breath to it: the pressure reaches full drive as
    // the first segment starts, and builds into adducted folds or behind the first constriction
    // rather than voicing ahead of the note. Speech and live notes keep their 20 ms lead.
    let breath_at = if sung { BREATH_SUNG_AT } else { 0.04 };
    let last = segs.last();
    let sonorant = last.is_some_and(|l| l.vowel.is_some()) || last.and_then(|l| l.def).is_some_and(|d| matches!(d.manner, Manner::Nasal | Manner::Approximant | Manner::Lateral | Manner::Tap | Manner::Trill));
    // how long the phrase's last note sounds at its end: back from the end over the sonorants that
    // close it, then over its vowel, and over a vowel right before that only at the same pitch (a
    // diphthong's two halves; the note before in a melisma or a hiatus has its own pitch and is
    // not this note). No vowel there: the closing sonorants alone (a hummed or syllabic ending).
    let closing = |g: &Seg| g.vowel.is_none() && g.def.is_some_and(|d| matches!(d.manner, Manner::Nasal | Manner::Approximant | Manner::Lateral | Manner::Tap | Manner::Trill));
    let mut from = segs.len();
    while from > 0 && closing(&segs[from - 1]) {
        from -= 1;
    }
    if from > 0 && segs[from - 1].vowel.is_some() {
        let pitch = segs[from - 1].f0;
        from -= 1;
        while from > 0 && segs[from - 1].vowel.is_some() && segs[from - 1].f0 == pitch {
            from -= 1;
        }
    }
    let room = if from < segs.len() { end - times[from].t0 } else { 0.0 };
    // a sung phrase that ends on a vowel or sonorant is let go by the folds, with the breath still
    // on, where the last voiced stretch is long enough to keep its tone until the opening starts
    let let_go = sung && sonorant && !open_end && room >= LET_GO_ROOM;
    let breath_end = if let_go { end + LET_GO_BREATH } else { end };
    gestures.push(Gesture::new(o.t0 + breath_at, breath_end, BREATH_RAMP_IN, if open_end { 0.07 } else { BREATH_RAMP_OUT }, 1.0, one(ControlKey::BREATH, 1.0)).label("breath"));
    // ---- end of the breath group: the folds part as the breath stops, so a final obstruent is
    // released into silence instead of into an added vowel ("cat-uh"). After a spoken vowel or
    // sonorant they part once the pressure has fallen, so the voice fades out instead of ending in
    // an [h]. A sung one ends the way a singer ends a note: the folds part slowly, from before the
    // vowel's end, while the breath is still there, and the tone thins over the last tenth of a
    // second instead of being cut off as the pressure crosses the voicing threshold.
    if !open_end {
        if let_go {
            let at = end + LET_GO_OPEN_AT;
            gestures.push(Gesture::new(at, end + EXHALE_HOLD, LET_GO_OPENING, EXHALE_CLOSE, LET_GO_STRENGTH, one(ControlKey::ABDUCTION, 0.22)).label(EXHALE_LABEL));
        } else {
            let at = end + if sonorant { QUICK_VOICED } else { QUICK_UNVOICED };
            gestures.push(Gesture::new(at, end + EXHALE_HOLD, 0.03, EXHALE_CLOSE, 6.0, one(ControlKey::ABDUCTION, 0.22)).label(EXHALE_LABEL));
        }
    }
    // ---- intonation: pitch targets on vowels
    let f0 = o.f0.unwrap_or(110.0);
    let accent = o.accent.unwrap_or(0.14);
    let total = js_max(0.2, end - o.t0);
    // the nuclear accent: the phrase's last primary-stressed vowel, a bigger excursion that falls
    // (statements) into the final low; earlier accents are smaller (a "hat" pattern)
    let mut nuclear: isize = -1;
    for &i in &v_idx {
        if segs[i].stress == Some(1) && !segs[i].glide_from {
            nuclear = i as isize;
        }
    }
    // a front end that says each sound's pitch (`Segment::tone`): each holds up to the next that says one
    for (i, s) in segs.iter().enumerate() {
        let Some(st) = s.tone else { continue };
        let Span { t0, t1 } = times[i];
        let from = t0 + TONE_LATE;
        let hold = (i + 1..segs.len()).find(|&j| segs[j].tone.is_some()).map_or(t1, |j| times[j].t0 + TONE_LATE - 0.03);
        gestures.push(Gesture::new(from, js_max(from + 0.01, hold), 0.06, 0.06, 1.0, one(ControlKey::F0, f0 * crate::math::pow(2.0, st / 12.0))).label("pitch"));
    }
    for (n, &i) in v_idx.iter().enumerate() {
        if segs[i].tone.is_some() {
            continue;
        }
        let s = &segs[i];
        let Span { t0, t1 } = times[i];
        // pitch holds through the consonants up to the next vowel (instead of sagging to the base)
        let hold = if n < v_idx.len() - 1 { js_max(t1, times[v_idx[n + 1]].t0 - 0.03) } else { t1 };
        let mut target: f64;
        let has_f0 = truthy(s.f0);
        if has_f0 {
            target = s.f0.unwrap();
        } else {
            let prog = (t0 - o.t0) / total;
            let decl = 1.0 - 0.1 * prog;
            let is_nuclear = i as isize == nuclear;
            let acc = if s.stress == Some(1) {
                1.0 + (if is_nuclear { accent * 1.8 } else { accent })
            } else if s.stress == Some(2) {
                1.0 + accent * 0.5
            } else {
                1.0
            };
            target = f0 * decl * acc;
            let last = n == v_idx.len() - 1;
            if last && o.intonation == Some(Intonation::Question) {
                target = f0 * 1.35;
            }
            if last && o.intonation.unwrap_or(Intonation::Statement) == Intonation::Statement {
                if is_nuclear && t1 - t0 > 0.08 {
                    // accent peak early in the vowel, then the fall within it
                    gestures.push(Gesture::new(t0, t0 + 0.35 * (t1 - t0), 0.05, 0.05, 1.0, one(ControlKey::F0, target)).label("pitch"));
                    gestures.push(Gesture::new(t0 + 0.55 * (t1 - t0), t1, 0.06, 0.06, 1.0, one(ControlKey::F0, f0 * 0.82)).label("pitch"));
                    continue;
                }
                target = f0 * 0.82;
            }
        }
        let r = if has_f0 && sung { pitch_ramp(t1 - t0) } else { 0.06 };
        gestures.push(Gesture::new(t0, if has_f0 { t1 } else { hold }, r, r, if has_f0 { 6.0 } else { 1.0 }, one(ControlKey::F0, target)).label("pitch"));
    }
    // sung: a consonant given its note's pitch holds it, so the pitch moves during an onset
    // consonant and has arrived when the vowel starts
    for (i, s) in segs.iter().enumerate() {
        // A live key can hold a nasal as its nucleus (Japanese ん).
        // Leave preceding nasal onsets and the previous note's coda alone.
        let held_nasal = open_end && i + 1 == segs.len() && s.def.is_some_and(|d| d.manner == Manner::Nasal);
        if (sung || held_nasal) && s.vowel.is_none() && truthy(s.f0) {
            let Span { t0, t1 } = times[i];
            let r = pitch_ramp(t1 - t0);
            gestures.push(Gesture::new(t0, t1, r, r, 6.0, one(ControlKey::F0, s.f0.unwrap())).label("pitch"));
        }
    }
    if rate > 1.0 {
        shorten_timing(&mut gestures[first_gesture..], rate);
    }
    let last = times.last().map_or((end, end), |x| (x.t0, x.t1));
    Timing { end, last }
}

/// The share of an affricate's span that is closure, the rest being frication (the TSP speakers'
/// /tʃ/: about 55 ms of closure, 60-65 ms of frication and a fading tail; their /dʒ/: 45-55, about 45).
const AFFRICATE_CLOSURE: f64 = 0.45;

/// An affricate's folds: apart by `open` for the frication, and together again by `t1`, as it ends. A
/// span too short for the 30 ms closing (a fast sung note) closes faster, so the breath doesn't spill
/// into the vowel.
fn affricate_folds(open: f64, t1: f64) -> Gesture {
    let (hold, closing) = if t1 - open > 0.03 { (t1 - 0.03, 0.03) } else { (open, t1 - open) };
    Gesture::new(open, hold, 0.035, closing, 6.0, one(ControlKey::ABDUCTION, 0.36))
}

/// How much later a nasal's closure is aimed than its span's start (s). `oral_gestures_into` brings
/// contact to about its `a` (a median 0-9 ms early in running speech), but a nasal is heard from when
/// the oral area falls under about 0.05 cm², when the sound has already left for the nose, and that
/// is where MFA starts it on a render: a median 7-13 ms before the span at the lips, 14-18 at the
/// tip, 19-20 at the dorsum. Klatt's durations are acoustic, so a span starts where it sounds closed
/// (hill-climb log, experiment 25). A short sung nasal keeps the 30 ms a stop's delay leaves.
fn nasal_closure_delay(place: &str) -> f64 {
    match place {
        "bilabial" | "labiodental" => 0.01,
        "velar" | "uvular" | "palatal" => 0.02,
        _ => 0.015,
    }
}

/// How much later a stop's closure is aimed than its span's start (s), where the sound before it runs
/// up to the closure. `oral_gestures_into` brings contact to about its `a`, and the sound has gone by
/// then. After a vowel the level is 10 dB down and MFA starts the stop a median 3-8 ms before the span
/// at the lips, 13-27 at the tip, 9-15 at the dorsum, with the voicing and the body making no steady
/// difference. A nasal's numbers don't carry over: a lip closure stays loud until nearly shut, and
/// a nasal's sound leaves for the nose. After a sibilant the noise falls as the closing area nears its
/// channel's, and at the tip the tongue is already up: 16-23, 25-35, 14-21. Nothing to aim for
/// otherwise: a pause, stop or nasal before it has nothing running up to the closure, /f t/ closes on
/// time, and after /ɹ l/ the tip closes late already (hill-climb log, experiment 26). The tip's 19 centres its fall
/// in running speech with the lungs' port fixed (experiment 32).
fn stop_closure_delay(place: &str, prev: Option<&Seg>) -> f64 {
    let Some(prev) = prev else { return 0.0 };
    let (lips, tip, dorsum) = if prev.vowel.is_some() {
        (0.005, 0.019, 0.015)
    } else if matches!(prev.ipa, "s" | "z" | "ʃ" | "ʒ") {
        (0.02, 0.03, 0.02)
    } else {
        return 0.0;
    };
    match place {
        "bilabial" | "labiodental" => lips,
        "velar" | "uvular" | "palatal" => dorsum,
        _ => tip,
    }
}

/// How firmly a palatalized consonant's tongue body is held (the overlapping vowel has 1.0, the
/// consonant's own articulators 40), and how long it takes to take and let go of the posture (s)
const PALATAL_STRENGTH: f64 = 3.0;
const PALATAL_RAMP: f64 = 0.04;

/// The tongue body's posture for a palatalized consonant: /j/'s, on the coordinates the consonant
/// itself does not use. A velar closes with the body's height, so only its front-back
/// place moves (fronted); a consonant with no free body coordinate (palatals, uvulars, /w/, /ɫ/,
/// glottals) has nothing to add.
///
/// /j/'s tongue is where /j/ puts it in the head, taken into the jaw's frame at the jaw a
/// consonant is held at ([`HELD_JAW`]; /j/ holds its own, which the consonant does not take).
fn palatal_body(def: &PhonemeDef, body: BodyMix) -> Option<ArticPatch> {
    let j = phoneme("j", body)?;
    let (Some(x), Some(y), Some(jaw)) = (j.targets.get(ArticKey::TbX), j.targets.get(ArticKey::TbY), j.tongue_jaw) else { return None };
    let head = tongue_body_in_head(jaw, x, y);
    let t = tongue_body_in_jaw(HELD_JAW, head.x, head.y);
    let mut out = ArticPatch::default();
    for (k, x) in [(ArticKey::TbX, t.x), (ArticKey::TbY, t.y)] {
        if !def.dominant.contains(&k) {
            out.set(k, x);
        }
    }
    (!out.is_empty() && def.place != "palatal" && def.manner != Manner::Glottal).then_some(out)
}

/// Fast speech: segments shrink by the rate, so the gestures' ramps and release holds must shrink
/// too. With fixed ones, a stop's closure outlasted the short vowel after it: at rate 1.8 the /ɑ/
/// of "ɑtɑtɑ" never opened (tests/fast_speech.rs). Pitch and breath gestures keep their ramps.
fn shorten_timing(gestures: &mut [Gesture], rate: f64) {
    for g in gestures.iter_mut().filter(|g| !g.targets.has(ControlKey::F0) && !g.targets.has(ControlKey::BREATH)) {
        g.ramp_in /= rate;
        g.ramp_out /= rate;
        g.release_hold = g.release_hold.map(|h| h / rate);
    }
}

/// Front-to-back order of the oral places of articulation.
fn place_rank(place: &str) -> Option<u8> {
    Some(match place {
        "bilabial" => 0,
        "labiodental" => 1,
        "dental" => 2,
        "alveolar" => 3,
        "postalveolar" => 4,
        "retroflex" => 5,
        "palatal" => 6,
        "velar" => 7,
        "uvular" => 8,
        _ => return None,
    })
}

/// How much later a pre-placed closure behind another stop's closure is aimed (s): the time its
/// shorter travel saves, so it seals as the front closure opens.
const PLACED_CLOSURE_DELAY: f64 = 0.025;
/// An aspirated stop's voice onset time when its front end doesn't say (English's), in seconds.
const DEFAULT_VOT: f64 = 0.05;

/// Whether stop `i` closes behind the closure of the stop before it, with its own articulators
/// already set by the consonant before that one (/t/ in /ɹpt/: the tip is up for the /ɹ/ and
/// stays free during the lip closure; a rhotic vowel raises it too). After any other vowel ("apt",
/// "napkin") the timing is unchanged.
fn pre_placed_behind_closure(segs: &[Seg], i: usize) -> bool {
    let (Some(def), Some(prev)) = (segs[i].def.as_ref(), i.checked_sub(1).and_then(|j| segs[j].def.as_ref())) else { return false };
    if def.manner != Manner::Stop || prev.manner != Manner::Stop || !closes_in_front(prev.place, def.place) || i < 2 {
        return false;
    }
    let before = &segs[i - 2];
    let rhotic = before.vowel.as_ref().filter(|v| v.get(ArticKey::TtCurl).unwrap_or(0.0) > 0.05);
    let Some(tg) = before.def.as_ref().map(|d| &d.targets).or(rhotic) else { return false };
    def.dominant.iter().all(|k| tg.get(*k).is_some())
}

/// Whether a closure at `front` lies in front of one at `back`.
fn closes_in_front(front: &str, back: &str) -> bool {
    matches!((place_rank(front), place_rank(back)), (Some(f), Some(b)) if f < b)
}

/// Ramps of a given pitch (a sung note's) on a segment `dur` long: 60 ms, but at most half the
/// segment. A ramp-in starts before the segment, so in a fast run a full 60 ms would pull the
/// previous vowel off its note for most of its length.
fn pitch_ramp(dur: f64) -> f64 {
    js_min(0.06, js_max(0.008, 0.5 * dur))
}

/// Where an alveolar's tongue body is fronted to (the alveolar F2 locus), head frame (template cm).
const ALVEOLAR_FRONTING: (f64, f64) = (3.2, 7.4);

/// [`ALVEOLAR_FRONTING`] as targets for a tongue carried by a jaw at `jaw` (the jaw frame).
pub(crate) fn alveolar_fronting(jaw: f64) -> Targets {
    let t = tongue_body_in_jaw(jaw, ALVEOLAR_FRONTING.0, ALVEOLAR_FRONTING.1);
    Targets::default().with(ArticKey::TbX, t.x).with(ArticKey::TbY, t.y)
}

/// Oral gestures for one consonant constriction held acoustically from `a` to `b` (closure to
/// release): a dominant gesture on the consonant's own articulators and a weak one on the rest.
/// Movement latencies are compensated so that contact and the acoustic release land about on a and
/// b. The closure is heard earlier than contact: see `nasal_closure_delay`, `stop_closure_delay`.
pub fn oral_gestures(def: &PhonemeDef, tg: &ArticPatch, a: f64, b: f64, speed: f64, label: &str) -> Vec<Gesture> {
    let mut out = Vec::with_capacity(4);
    oral_gestures_into(def, tg, a, b, speed, label, &mut out);
    out
}

/// [`oral_gestures`], appended to `out` (at most four gestures; no allocation when `out` has
/// room for them).
pub fn oral_gestures_into(def: &PhonemeDef, tg: &ArticPatch, a: f64, b: f64, speed: f64, label: &str, out: &mut Vec<Gesture>) {
    let mut dom = ArticPatch::default();
    let mut sec = ArticPatch::default();
    for (k, v) in tg.iter() {
        if def.dominant.contains(&k) {
            dom.set(k, v);
        } else {
            sec.set(k, v);
        }
    }
    // the dorsum is heavy: its releases are slower than tip and lip releases (a tongue-body
    // constriction that holds its jaw, which carries the tongue, is one too)
    let body_only = def.dominant.iter().all(|k| matches!(k, ArticKey::TbX | ArticKey::TbY | ArticKey::Root | ArticKey::Jaw));
    let sp = if body_only { 1.0 + (speed - 1.0) * 0.35 } else { speed };
    // articulators need ~10–15 ms to climb out of the overshoot (contact) target, so the
    // gesture releases early and the acoustic release lands on the planned boundary:
    // measured movement latencies (closure lag / release lag) per articulator class
    let closing = matches!(def.manner, Manner::Stop | Manner::Nasal | Manner::Affricate);
    let lips_only = def.dominant.iter().all(|k| *k == ArticKey::LipAp || *k == ArticKey::Labiodental);
    let lead = if closing { if body_only { 0.034 } else if lips_only { 0.019 } else { 0.02 } } else { 0.0 };
    // a consonant must own its constriction articulators (Task-Dynamics style): at strength 40
    // the overlapping vowel contributes ~2 %, so closures seal instead of being diluted
    let early = if closing { if body_only { 0.024 } else if lips_only { 0.022 } else { 0.031 } } else { 0.008 };
    if !dom.is_empty() {
        out.push(Gesture::new(a - early, js_max(a + 0.01, b - lead), 0.03, if body_only { 0.03 } else { 0.018 }, 40.0, artic_targets(&dom)).speed(sp).release_hold(0.045).label(label));
    }
    // alveolars front the tongue body during the closure (the alveolar F2 locus, ~1.8 kHz)
    let alveolar = def.place == "alveolar" && tg.get(ArticKey::TbX).is_none() && matches!(def.manner, Manner::Stop | Manner::Nasal | Manner::Fricative | Manner::Affricate | Manner::Tap);
    if alveolar {
        out.push(Gesture::new(a, b, 0.05, 0.05, 1.2, alveolar_fronting(HELD_JAW)).label(label));
    }
    if !sec.is_empty() {
        // a velar's front–back place follows the vowel (fronted /k/ in "key", backed in "caw"):
        // its own tbX only weakly, so the F2 locus moves with the vowel as in natural speech
        let place = if body_only { sec.get(ArticKey::TbX) } else { None };
        if place.is_some() {
            sec.values[ArticKey::TbX.index()] = None;
        }
        if !sec.is_empty() {
            out.push(Gesture::new(a, b, 0.05, 0.05, 2.2, artic_targets(&sec)).label(label));
        }
        if let Some(x) = place {
            out.push(Gesture::new(a, b, 0.05, 0.05, 0.25, one(ArticKey::TbX, x)).label(label));
        }
    }
}

/// One phrase of [`plan_phrases`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhraseInput {
    pub segments: Vec<Segment>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intonation: Option<Intonation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pause: Option<f64>,
}

/// Plan consecutive phrases (each with its own breath group and intonation) from t0.
/// `o.intonation` is ignored (each phrase brings its own).
pub fn plan_phrases(phrases: &[PhraseInput], o: &PlanOptions) -> Plan {
    let mut all = Plan { gestures: Vec::new(), segments: Vec::new(), end: o.t0 };
    let mut t = o.t0;
    for p in phrases {
        let plan = plan_utterance(&p.segments, &PlanOptions { t0: t, intonation: Some(p.intonation.unwrap_or(Intonation::Statement)), ..o.clone() });
        all.gestures.extend_from_slice(&plan.gestures);
        all.segments.extend(plan.segments);
        t = plan.end + p.pause.unwrap_or(0.25);
        all.end = plan.end;
    }
    all
}
