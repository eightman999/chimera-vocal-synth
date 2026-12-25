//! Sung vowel openness: with `SongOptions::openness` above 0 every vowel's mouth opens as a choir's
//! does. The jaw carries the tongue body down (held forward, where it was in the head) as far as the
//! vowel allows, lifting a close vowel's F1 by 65-140 Hz; past that the mouth opens in front of the
//! tongue, and the lips open with the teeth (/i e/'s to 2.4 cm, /o/'s 1.8, /ɯ/'s 0.9). /a/'s jaw goes
//! 1.65 -> 3.4 cm (two fingers), and to three above the passaggio (`PitchAdapt`). /e o æ/ are blended
//! toward a more open neighbour, /ɯ/'s lips rounded a little toward /u/'s, and the spread lips of the
//! others taken in (width 1 -> 0.5, protrusion +0.3), which darkens /i/ and /e/. At 0 (or NaN, or
//! unset) every plan is what it was; speech never sees it.
use chimera::airway::frequency::{find_peaks, transfer_function};
use chimera::anatomy::human::{ArticKey, ArticPatch, BODY_MALE, BodyName, NEUTRAL, rest_tip, tongue_body_in_head};
use chimera::phonetics::planner::{PlanOptions, sung_vowel_artic, vowel_artic};
use chimera::phonetics::sing::{SongOptions, SungNote, plan_song};
use chimera::phonetics::{Segment, Syllable};
use chimera::voice::human_airway::HumanAirway;
use chimera::voice::human_voice::{HumanVoice, SourcePatch};

const FS: f64 = 48000.0;

fn syl(onset: &str, vowel: &str, end: bool) -> Syllable {
    let onset = if onset.is_empty() { vec![] } else { vec![Segment::new(onset)] };
    Syllable { text: vowel.into(), onset, nucleus: Segment::new(vowel), word_end: true, phrase_end: end, ..Default::default() }
}

#[test]
fn openness_zero_leaves_the_plan_as_it_was() {
    let notes: Vec<SungNote> = [("m", "i", false), ("k", "ɯ", false), ("l", "a", false), ("s", "u", true)]
        .iter()
        .enumerate()
        .map(|(n, (o, v, e))| SungNote { midi: 57.0 + n as f64, beats: 1.0, syl: syl(o, v, *e) })
        .collect();
    let plan = |openness: f64| plan_song(&notes, &SongOptions { body: "male".into(), bpm: 60.0, t0: 0.5, openness, ..Default::default() });
    // (unset targets are NaN, which never compares equal: compare the printed gestures)
    let plain = format!("{:?}", plan_song(&notes, &SongOptions { body: "male".into(), bpm: 60.0, t0: 0.5, ..Default::default() }).gestures);
    assert_eq!(format!("{:?}", plan(0.0).gestures), plain);
    assert_eq!(format!("{:?}", plan(f64::NAN).gestures), plain);
    assert_ne!(format!("{:?}", plan(1.0).gestures), plain);
}

fn same_keys(a: &ArticPatch, b: &ArticPatch, skip: Option<ArticKey>) {
    for k in ArticKey::ALL {
        if Some(k) != skip {
            assert_eq!(a.get(k), b.get(k), "{k:?}");
        }
    }
}

/// The tongue body where it is in the head (its articulator values are in the jaw's frame).
fn head(p: &ArticPatch) -> (f64, f64) {
    let h = tongue_body_in_head(p.get(ArticKey::Jaw).unwrap(), p.get(ArticKey::TbX).unwrap(), p.get(ArticKey::TbY).unwrap());
    (h.x, h.y)
}

#[test]
fn the_articulation_opens_the_jaw_and_carries_the_tongue_down() {
    let m = || "male".into();
    let (spoken, sung) = (vowel_artic("i", m()).unwrap(), sung_vowel_artic("i", m(), 1.0).unwrap());
    assert!(sung.get(ArticKey::Jaw).unwrap() >= 1.0 - 1e-9);
    // the jaw opened 0.59 cm carries /i/'s tongue body down; it is held forward, where it was
    let ((x0, y0), (x1, y1)) = (head(&spoken), head(&sung));
    assert!(y1 < y0 - 0.3, "/i/ tongue body {y0:.2} -> {y1:.2}");
    assert!((x1 - x0).abs() < 1e-9, "/i/ tongue body moved back {x0:.3} -> {x1:.3}");
    // /i/'s lips are not pulled sideways: narrower and a little forward
    assert!((sung.get(ArticKey::LipWidth).unwrap() - 0.5).abs() < 1e-9, "/i/ LipWidth {:?}", sung.get(ArticKey::LipWidth));
    assert!((sung.get(ArticKey::LipProt).unwrap() - (0.6 * 0.0 + 0.3)).abs() < 0.05, "/i/ LipProt {:?}", sung.get(ArticKey::LipProt));
    // /a/: taller (the jaw +1.75, the lips 0.6 past the teeth) and wider; the tongue body down with
    // the jaw as far as 2.4 cm and not back, the root and larynx its own
    let (a, sa) = (vowel_artic("a", m()).unwrap(), sung_vowel_artic("a", m(), 1.0).unwrap());
    let d = |k: ArticKey| sa.get(k).unwrap() - a.get(k).unwrap();
    assert!((d(ArticKey::Jaw) - 1.75).abs() < 2e-3 && (sa.get(ArticKey::LipAp).unwrap() - sa.get(ArticKey::Jaw).unwrap() - 0.6).abs() < 2e-3, "/a/ jaw {:+.2} lips {:+.2}", d(ArticKey::Jaw), d(ArticKey::LipAp));
    assert!((d(ArticKey::LipWidth) - 0.35).abs() < 2e-3 && d(ArticKey::LipProt).abs() < 2e-3, "/a/ width {:+.2} prot {:+.2}", d(ArticKey::LipWidth), d(ArticKey::LipProt));
    for k in [ArticKey::Root, ArticKey::Larynx] {
        assert_eq!(sa.get(k), a.get(k), "/a/ {k:?}");
    }
    let ((x0, y0), (x1, y1)) = (head(&a), head(&sa));
    assert!(y1 < y0 && (x1 - x0).abs() < 1e-9, "/a/ tongue body ({x0:.2}, {y0:.2}) -> ({x1:.2}, {y1:.2})");
    // /e/: the whole unspreading, the lips open with the teeth
    let se = sung_vowel_artic("e", m(), 1.0).unwrap();
    assert!((se.get(ArticKey::LipAp).unwrap() - se.get(ArticKey::Jaw).unwrap() - 0.6).abs() < 1e-9);
    assert!((se.get(ArticKey::LipWidth).unwrap() - 0.5).abs() < 1e-9 && (se.get(ArticKey::LipProt).unwrap() - 0.3).abs() < 0.02);
    // 0 and NaN are the spoken vowel
    same_keys(&sung_vowel_artic("i", m(), 0.0).unwrap(), &spoken, None);
    same_keys(&sung_vowel_artic("i", m(), f64::NAN).unwrap(), &spoken, None);
    same_keys(&sung_vowel_artic("a", m(), 0.0).unwrap(), &a, None);
    assert!(sung_vowel_artic("zz", m(), 1.0).is_none());
    // /ɯ/: the tongue body carried down, the lips rounder (between /ɯ/'s and /u/'s)
    let (w, sw, u) = (vowel_artic("ɯ", m()).unwrap(), sung_vowel_artic("ɯ", m(), 1.0).unwrap(), vowel_artic("u", m()).unwrap());
    assert!(head(&sw).1 < head(&w).1);
    let (p0, p, p1) = (w.get(ArticKey::LipProt).unwrap(), sw.get(ArticKey::LipProt).unwrap(), u.get(ArticKey::LipProt).unwrap());
    assert!((p0 < p && p < p1) || (p1 < p && p < p0), "LipProt /ɯ/ {p0} sung {p} /u/ {p1}");
    assert!(sw.get(ArticKey::Jaw).unwrap() >= 1.0 - 1e-9);
    // /u/: the tongue body carried down, the lips as round, taller
    let su = sung_vowel_artic("u", m(), 1.0).unwrap();
    for k in [ArticKey::LipProt, ArticKey::LipWidth] {
        assert_eq!(su.get(k), u.get(k), "{k:?}");
    }
    assert!(head(&su).1 < head(&u).1);
    // the close rounded vowels get no wider and no flatter
    for v in ["u", "ɯ"] {
        let (x, sx) = (vowel_artic(v, m()).unwrap(), sung_vowel_artic(v, m(), 1.0).unwrap());
        assert!(sx.get(ArticKey::LipWidth).unwrap() <= x.get(ArticKey::LipWidth).unwrap() + 1e-9, "/{v}/ wider");
        assert!(sx.get(ArticKey::LipProt).unwrap() >= x.get(ArticKey::LipProt).unwrap() - 1e-9, "/{v}/ flatter");
    }
}

#[test]
fn every_vowels_mouth_opens_when_sung() {
    // a choir's mouth: at the Solo style's 0.65 お's lips were a 4 mm slit and え's teeth 0.7 cm apart.
    // (least teeth, lips in cm at 0.65)
    for (v, teeth, lips) in [("a", 2.7, 2.8), ("e", 1.3, 1.7), ("o", 1.5, 1.0), ("i", 1.1, 1.4), ("ɯ", 1.1, 0.4)] {
        for body in ["male", "female", "child"] {
            let p = sung_vowel_artic(v, body.into(), 0.65).unwrap();
            let (j, l) = (p.get(ArticKey::Jaw).unwrap(), p.get(ArticKey::LipAp).unwrap());
            println!("{body} /{v}/ teeth {j:.2}, lips {l:.2} cm");
            assert!(j >= teeth && l >= lips - 0.15, "{body} /{v}/ teeth {j:.2}, lips {l:.2} cm");
        }
    }
    // and あ to three fingers above the passaggio, in the voice itself (the articulators reach it)
    let notes = [SungNote { midi: 79.0, beats: 3.0, syl: syl("", "a", true) }];
    let o = SongOptions { body: "female".into(), bpm: 60.0, t0: 0.3, openness: 1.0, pitch_adapt: 1.0, ..Default::default() };
    let p = plan_song(&notes, &o);
    let mut v = HumanVoice::new(FS, chimera::anatomy::human::BODY_FEMALE, 1);
    v.set_source(&SourcePatch { f0: Some(784.0), voiced: Some(true), pressure: Some(9.0), tension: Some(0.55), ..Default::default() });
    v.schedule(&p.gestures);
    let (mut buf, mut jaw) = ([0.0f32; 128], 0.0f64);
    for _ in 0..(3.0 * FS / 128.0) as usize {
        v.render(&mut buf);
        assert!(buf.iter().all(|x| x.is_finite()));
        jaw = jaw.max(v.artic.x.jaw);
    }
    println!("female /a/ on G5: teeth {jaw:.2} cm");
    assert!(jaw > 4.4, "teeth {jaw:.2} cm");
}

/// F1 and F2 (Hz) of the adult male's airway at a vowel's articulation, from the transfer
/// function, and the 2.4-3.4 kHz band against 0.3-0.8 kHz (dB). The tongue tip is where the voice
/// leaves it, resting at the patch's own jaw and tongue body (`rest_tip`): at NEUTRAL's tip /a/'s
/// F1 measured 679 Hz against the calibrated 725.
fn formants(patch: &ArticPatch) -> (f64, f64) {
    let (f1, f2, _) = formants_and_ring(patch);
    (f1, f2)
}

fn formants_and_ring(patch: &ArticPatch) -> (f64, f64, f64) {
    let mut air = HumanAirway::new(96000.0, BodyName::Male.body());
    let freqs: Vec<f64> = (0..800).map(|i| 50.0 + 10.0 * i as f64).collect();
    let mut p = patch.clone();
    if p.get(ArticKey::TtX).is_none() {
        let g = |k: ArticKey| patch.get(k).unwrap_or(NEUTRAL.get(k));
        let tip = rest_tip(g(ArticKey::Jaw), g(ArticKey::TbX), g(ArticKey::TbY));
        p.set(ArticKey::TtX, tip.x);
        p.set(ArticKey::TtY, tip.y);
    }
    air.apply(&p.apply_to(&NEUTRAL), 0.0);
    let tf = transfer_function(&air.net.linear_elements(), air.pharynx.first_node(), &freqs, &[air.glottis_port]);
    let band = |lo: f64, hi: f64| {
        let s: Vec<f64> = freqs.iter().zip(&tf.mag).filter(|(f, _)| (lo..hi).contains(*f)).map(|(_, m)| 20.0 * chimera::math::log10(*m)).collect();
        s.iter().sum::<f64>() / s.len() as f64
    };
    let pk = find_peaks(&freqs, &tf.mag, 150.0);
    (pk[0].freq, pk[1].freq, band(2400.0, 3400.0) - band(300.0, 800.0))
}

#[test]
fn the_open_vowel_opened_taller_keeps_f1_and_brightens() {
    // /a/ sung: F1 725 -> 757 (+4 %), F2 1452 -> 1521 (+5 %) (male, transfer function)
    let (f1_0, f2_0, r0) = formants_and_ring(&vowel_artic("a", "male".into()).unwrap());
    let (f1_1, f2_1, r1) = formants_and_ring(&sung_vowel_artic("a", "male".into(), 1.0).unwrap());
    println!("/a/ F1 {f1_0:.0} -> {f1_1:.0}, F2 {f2_0:.0} -> {f2_1:.0}, ring band {r0:+.1} -> {r1:+.1} dB");
    assert!(f1_1 >= 0.97 * f1_0, "/a/ F1 {f1_0:.0} -> {f1_1:.0}");
    assert!((f2_1 - f2_0).abs() < 0.06 * f2_0, "/a/ F2 {f2_0:.0} -> {f2_1:.0}");
    assert!(r1 > r0 + 0.3, "/a/ ring band {r0:+.1} -> {r1:+.1} dB");
}

#[test]
fn unspread_lips_darken_the_front_vowels() {
    // the sung /i/ and /e/ with and without the unspreading: /i/ F2 2060 -> 2024, /e/ 1929 -> 1884
    let m = || "male".into();
    for v in ["i", "e"] {
        let sung = sung_vowel_artic(v, m(), 1.0).unwrap();
        let mut spread = sung.clone();
        spread.set(ArticKey::LipWidth, 1.0);
        spread.set(ArticKey::LipProt, sung.get(ArticKey::LipProt).unwrap() - 0.3);
        let ((_, f2s), (_, f2)) = (formants(&spread), formants(&sung));
        println!("/{v}/ F2 spread {f2s:.0}, sung {f2:.0}");
        assert!(f2 < f2s - 15.0 && f2 > 0.96 * f2s, "/{v}/ F2 {f2s:.0} -> {f2:.0}");
    }
}

#[test]
fn f1_rises_by_the_near_close_step_and_f2_stays() {
    let at = |v: &str, w: f64| formants(&sung_vowel_artic(v, "male".into(), w).unwrap());
    // a front close vowel goes toward its close-mid neighbour, short of it: /i/ F1 337 -> 352 -> 421
    // (/e/ 465), F2 2224 -> 2024 (−9 %)
    let ((f1_0, f2_0), (f1_h, _), (f1_1, f2_1)) = (at("i", 0.0), at("i", 0.5), at("i", 1.0));
    let (f1_open, _) = formants(&vowel_artic("e", "male".into()).unwrap());
    println!("/i/ F1 {f1_0:.0} -> {f1_h:.0} -> {f1_1:.0} (opener {f1_open:.0}), F2 {f2_0:.0} -> {f2_1:.0}");
    assert!(f1_1 >= f1_0 + 50.0, "/i/: F1 {f1_0:.0} -> {f1_1:.0}");
    assert!(f1_1 < f1_open, "/i/ became its neighbour: F1 {f1_1:.0} against {f1_open:.0}");
    assert!((f2_1 - f2_0).abs() < 0.12 * f2_0, "/i/: F2 {f2_0:.0} -> {f2_1:.0}");
    assert!(f1_0 < f1_h && f1_h < f1_1, "/i/: F1 {f1_0:.0}, {f1_h:.0}, {f1_1:.0}");
    // the others opened, nowhere near /a/ (nor a schwa): F1 /ɯ/ 341 -> 449, /u/ 378 -> 443, /ɨ/ 330 ->
    // 441; F2 /ɯ/ −7 %, /u/ +7 %, /ɨ/ −10 %
    let (f1_a, _) = formants(&vowel_artic("a", "male".into()).unwrap());
    for v in ["ɯ", "u", "ɨ"] {
        let ((f1_0, f2_0), (f1_h, _), (f1_1, f2_1)) = (at(v, 0.0), at(v, 0.5), at(v, 1.0));
        println!("/{v}/ F1 {f1_0:.0} -> {f1_h:.0} -> {f1_1:.0} (/a/ {f1_a:.0}), F2 {f2_0:.0} -> {f2_1:.0}");
        assert!(f1_1 >= f1_0 + 50.0, "/{v}/: F1 {f1_0:.0} -> {f1_1:.0}");
        assert!(f1_0 < f1_h && f1_h < f1_1, "/{v}/: F1 {f1_0:.0}, {f1_h:.0}, {f1_1:.0}");
        assert!(f1_1 < 520.0 && f1_1 <= f1_a - 150.0, "/{v}/ opened too far: F1 {f1_1:.0} against /a/ {f1_a:.0}");
        assert!((f2_1 - f2_0).abs() < 0.15 * f2_0, "/{v}/: F2 {f2_0:.0} -> {f2_1:.0}");
    }
}

/// The narrowest of the pharynx above the epilarynx (cm², the adult male airway's sections 5 on).
fn pharynx(patch: &ArticPatch) -> f64 {
    let mut air = HumanAirway::new(96000.0, BodyName::Male.body());
    let mut p = patch.clone();
    let g = |k: ArticKey| patch.get(k).unwrap_or(NEUTRAL.get(k));
    let tip = rest_tip(g(ArticKey::Jaw), g(ArticKey::TbX), g(ArticKey::TbY));
    p.set(ArticKey::TtX, tip.x);
    p.set(ArticKey::TtY, tip.y);
    air.apply(&p.apply_to(&NEUTRAL), 0.0);
    air.ph_areas.iter().skip(5).fold(f64::INFINITY, |m, x| m.min(*x))
}

#[test]
fn the_opened_jaw_does_not_narrow_the_pharynx() {
    // the tongue body is carried down, not back: measured (spoken -> sung, cm²) /a/ 2.23 -> 2.24,
    // /ɑ/ 1.66 -> 1.61, /ɔ/ 0.65 -> 0.64, /o/ 0.73 -> 0.71, /ɒ/ 0.39 -> 0.39, /u̠/ 0.21 -> 0.17. Carried
    // back as well, /ɑ/ went to 0.82, /ɔ/ 0.48, /ɒ/ 0.03 and Mandarin /u̠/ closed (F2 read 3.9 kHz).
    for v in ["a", "ɑ", "ɔ", "o", "ɒ", "u̠"] {
        let (p0, p1) = (pharynx(&vowel_artic(v, "male".into()).unwrap()), pharynx(&sung_vowel_artic(v, "male".into(), 1.0).unwrap()));
        println!("/{v}/ pharynx {p0:.2} -> {p1:.2} cm²");
        assert!(p1 >= 0.75 * p0, "/{v}/ pharynx {p0:.2} -> {p1:.2} cm²");
    }
    // /a/'s stays above 1 cm² with its taller jaw
    assert!(pharynx(&sung_vowel_artic("a", "male".into(), 1.0).unwrap()) > 1.0);
}

/// RMS level (dB) over 1.0-1.5 s of a held 2-beat vowel at 220 Hz, the output turned down so the
/// limiter is out of the way
fn level(vowel: &str, openness: f64) -> f64 {
    let notes = [SungNote { midi: 57.0, beats: 2.0, syl: syl("", vowel, true) }];
    let p = plan_song(&notes, &SongOptions { body: "male".into(), bpm: 60.0, t0: 0.5, openness, ..Default::default() });
    let mut v = HumanVoice::new(FS, BODY_MALE, 2);
    v.set_source(&SourcePatch { f0: Some(220.0), voiced: Some(true), pressure: Some(9.0), tension: Some(0.55), ..Default::default() });
    v.output_gain *= 0.125;
    v.schedule(&p.gestures);
    let mut x = vec![0.0f32; (FS * (p.end + 0.3)) as usize];
    for chunk in x.chunks_mut(128) {
        v.render(chunk);
    }
    assert!(x.iter().all(|s| s.is_finite()));
    let (a, b) = ((1.0 * FS) as usize, (1.5 * FS) as usize);
    10.0 * ((x[a..b].iter().map(|s| (*s as f64).powi(2)).sum::<f64>() / (b - a) as f64).log10())
}

#[test]
fn close_vowels_get_louder_and_open_ones_hold_their_level() {
    // measured: /i/ +7.5, /ɯ/ +8.0, /u/ +5.3, /a/ +0.6 dB (taller and its lips half unspread)
    let gain = |v: &str| level(v, 1.0) - level(v, 0.0);
    let (i, w, u, a) = (gain("i"), gain("ɯ"), gain("u"), gain("a"));
    println!("level change at openness 1: /i/ {i:+.1} dB, /ɯ/ {w:+.1} dB, /u/ {u:+.1} dB, /a/ {a:+.2} dB");
    assert!(i >= 3.0, "/i/ {i:+.1} dB");
    assert!(w >= 5.0, "/ɯ/ {w:+.1} dB");
    assert!(u >= 3.0, "/u/ {u:+.1} dB");
    assert!(a.abs() < 1.0, "/a/ {a:+.2} dB");
}

#[test]
fn speech_options_leave_openness_unset() {
    assert!(PlanOptions::default().openness.is_none());
}

#[test]
fn mid_vowels_sung_open_toward_their_neighbour() {
    let f = |v: &str, w: f64| formants(&sung_vowel_artic(v, "male".into(), w).unwrap());
    // F1 rises, and stays under the neighbour's
    for (v, toward) in [("e", "ɛ"), ("o", "ɔ"), ("æ", "a")] {
        let (was, now, next) = (f(v, 0.0), f(v, 0.65), f(toward, 0.65));
        println!("/{v}/ F1 {:.0} -> {:.0}, F2 {:.0} -> {:.0}; /{toward}/ {:.0} {:.0}", was.0, now.0, was.1, now.1, next.0, next.1);
        assert!(now.0 > was.0 + 15.0, "/{v}/ F1 {:.0} -> {:.0}", was.0, now.0);
        assert!(now.0 < next.0, "/{v}/ F1 {:.0} reached /{toward}/'s {:.0}", now.0, next.0);
    }
}
