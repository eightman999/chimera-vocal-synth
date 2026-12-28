//! Sung resonance posture (`SongOptions::style`, `posture`, `nasal`): a style moves every sung
//! vowel's throat (the larynx toward one height, the tongue root forward, the epilarynx narrowed)
//! from the speech posture to a sung one, raising the 2.4-3.4 kHz band (the singer's ring) by the
//! tract, not by EQ. `nasal` opens the velum a little on the vowels, whatever the style. With no
//! style (or "speech", or amount 0 or NaN) and no nasal the plan is what it was.
use chimera::airway::frequency::{find_peaks, transfer_function};
use chimera::anatomy::human::{ArticKey, ArticPatch, BodyName, NEUTRAL, rest_tip};
use chimera::control::score::Gesture;
use chimera::phonetics::planner::{PlanOptions, SungPosture, sung_vowel_artic};
use chimera::phonetics::sing::{NoteOnOptions, SongOptions, SungNote, plan_note_on, plan_song, style_posture};
use chimera::phonetics::{Segment, Syllable};
use chimera::voice::human_airway::HumanAirway;
use chimera::voice::human_voice::{HumanVoice, SourcePatch, oversample_for};

const VOWELS: [&str; 6] = ["a", "e", "i", "o", "u", "ɯ"];

fn syl(onset: &str, vowel: &str, end: bool) -> Syllable {
    let onset = if onset.is_empty() { vec![] } else { vec![Segment::new(onset)] };
    Syllable { text: vowel.into(), onset, nucleus: Segment::new(vowel), word_end: true, phrase_end: end, ..Default::default() }
}

/// "sakura, mi" with stops and a nasal: a legato phrase of a, u, a, i, o, e, ɯ
fn phrase() -> Vec<SungNote> {
    [("s", "a", false), ("k", "u", false), ("ɾ", "a", false), ("m", "i", false), ("t", "o", false), ("n", "e", false), ("k", "ɯ", true)]
        .iter()
        .enumerate()
        .map(|(n, (o, v, e))| SungNote { midi: 57.0 + (n % 3) as f64, beats: 1.0, syl: syl(o, v, *e) })
        .collect()
}

fn opts(style: &str, posture: Option<f64>, nasal: f64) -> SongOptions {
    SongOptions { body: "male".into(), bpm: 90.0, t0: 0.5, openness: 1.0, style: style.into(), posture, nasal, ..Default::default() }
}

fn printed(o: &SongOptions) -> String {
    // (unset targets are NaN, which never compares equal: compare the printed gestures)
    format!("{:?}", plan_song(&phrase(), o).gestures)
}

#[test]
fn no_style_is_the_plan_as_it_was() {
    let plain = printed(&opts("", None, 0.0));
    for (style, amount) in [("speech", None), ("nonsense", None), ("choral", Some(0.0)), ("classical", Some(f64::NAN)), ("pop", Some(-1.0))] {
        assert_eq!(printed(&opts(style, amount, 0.0)), plain, "{style} at {amount:?}");
    }
    assert_eq!(printed(&opts("", None, f64::NAN)), plain);
    assert_ne!(printed(&opts("choral", None, 0.0)), plain);
    assert_ne!(printed(&opts("", None, 1.0)), plain);
    assert!(style_posture("", 1.0, 0.0).is_none());
    assert!(style_posture("choral", 0.0, 0.0).is_none());
    assert!(PlanOptions::default().posture.is_none());
    // the amount scales the pull, the root and the epilarynx
    let (full, half) = (style_posture("choral", 1.0, 0.0).unwrap(), style_posture("choral", 0.5, 0.0).unwrap());
    assert_eq!(half, SungPosture { larynx: full.larynx, pull: 0.5 * full.pull, root: 0.5 * full.root, epilarynx: 0.5 * full.epilarynx, ring_base: 0.5, velum: 0.0 });
    // posture without openness, and openness without posture, each change the plan on their own
    let no_open = |style: &str| format!("{:?}", plan_song(&phrase(), &SongOptions { openness: 0.0, ..opts(style, None, 0.0) }).gestures);
    assert_ne!(no_open("choral"), no_open(""));
}

/// F1..F4 (Hz) and the 2.4-3.4 kHz band against 0.3-0.8 kHz (dB) of the adult male's airway, from
/// the transfer function, the tongue tip resting where the voice leaves it.
fn measure(patch: &ArticPatch) -> (Vec<f64>, f64) {
    let mut air = HumanAirway::new(96000.0, BodyName::Male.body());
    let freqs: Vec<f64> = (0..800).map(|i| 50.0 + 10.0 * i as f64).collect();
    let mut p = patch.clone();
    let g = |k: ArticKey| patch.get(k).unwrap_or(NEUTRAL.get(k));
    let tip = rest_tip(g(ArticKey::Jaw), g(ArticKey::TbX), g(ArticKey::TbY));
    p.set(ArticKey::TtX, tip.x);
    p.set(ArticKey::TtY, tip.y);
    air.apply(&p.apply_to(&NEUTRAL), 0.0);
    let tf = transfer_function(&air.net.linear_elements(), air.pharynx.first_node(), &freqs, &[air.glottis_port]);
    let band = |lo: f64, hi: f64| {
        let s: Vec<f64> = freqs.iter().zip(&tf.mag).filter(|(f, _)| (lo..hi).contains(*f)).map(|(_, m)| 20.0 * chimera::math::log10(*m)).collect();
        s.iter().sum::<f64>() / s.len() as f64
    };
    (find_peaks(&freqs, &tf.mag, 150.0).iter().map(|p| p.freq).collect(), band(2400.0, 3400.0) - band(300.0, 800.0))
}

/// Each preset against the plain sung vowel (openness 1), adult male, transfer function. The drawn-out tube
/// brings F3 down with F4, below 2.4 kHz in classical /e i/, so they gain less in this band (+5.5 dB, from
/// +9) though the voice itself came 8 dB nearer real men's at 2.5-3 kHz (hill-climb log, "twenty singers").
#[test]
fn each_preset_raises_the_ring_and_keeps_the_vowels() {
    // (style, least ring gain dB, highest F4 Hz, how far F4 may rise Hz, F1 share, F2 share)
    for (style, ring_min, f4_max, f4_rise, f1_share, f2_share) in [("choral", 3.0, 3650.0, 0.0, 0.10, 0.08), ("classical", 5.0, 3300.0, 0.0, 0.10, 0.08), ("pop", 3.0, 3500.0, 0.0, 0.06, 0.06), ("kayo", 3.0, 3500.0, 0.0, 0.06, 0.06), ("enka", 2.5, 3500.0, 0.0, 0.08, 0.06)] {
        let p = style_posture(style, 1.0, 0.0).unwrap();
        for v in VOWELS {
            let plain = sung_vowel_artic(v, "male".into(), 1.0).unwrap();
            let mut sung = plain.clone();
            p.apply(&mut sung);
            let ((f0, r0), (f1, r1)) = (measure(&plain), measure(&sung));
            println!("{style} /{v}/: F1 {:.0} -> {:.0} ({:+.1} %), F2 {:.0} -> {:.0} ({:+.1} %), F3 {:.0} -> {:.0}, F4 {:.0} -> {:.0}, ring {r0:+.1} -> {r1:+.1} dB ({:+.1})", f0[0], f1[0], 100.0 * (f1[0] / f0[0] - 1.0), f0[1], f1[1], 100.0 * (f1[1] / f0[1] - 1.0), f0[2], f1[2], f0[3], f1[3], r1 - r0);
            assert!(f1.len() >= 4, "{style} /{v}/: {} resonances", f1.len());
            assert!(r1 - r0 >= ring_min, "{style} /{v}/: ring band {r0:+.1} -> {r1:+.1} dB");
            assert!(f1[3] < f4_max && f1[3] <= f0[3] + f4_rise, "{style} /{v}/: F4 {:.0} -> {:.0}", f0[3], f1[3]);
            assert!((f1[0] / f0[0] - 1.0).abs() < f1_share, "{style} /{v}/: F1 {:.0} -> {:.0}", f0[0], f1[0]);
            assert!((f1[1] / f0[1] - 1.0).abs() < f2_share, "{style} /{v}/: F2 {:.0} -> {:.0}", f0[1], f1[1]);
        }
    }
}

fn vowel_gestures<'a>(gs: &'a [Gesture], vowels: &[&str]) -> Vec<&'a Gesture> {
    gs.iter().filter(|g| vowels.contains(&g.label_str())).collect()
}

#[test]
fn the_vowels_share_one_larynx_and_the_ring() {
    for (style, larynx, epi) in [("choral", -0.4, 0.6), ("classical", -0.8, 0.8)] {
        let plan = plan_song(&phrase(), &opts(style, None, 0.0));
        let vs = vowel_gestures(&plan.gestures, &VOWELS);
        assert_eq!(vs.len(), 7);
        for g in vs {
            let at = |k: ArticKey| g.targets.get(k).unwrap();
            assert!((at(ArticKey::Larynx) - larynx).abs() < 1e-9, "{style} /{}/ larynx {}", g.label_str(), at(ArticKey::Larynx));
            assert!((at(ArticKey::Epilarynx) - epi).abs() < 1e-9, "{style} /{}/ epilarynx", g.label_str());
        }
    }
    // enka too, a little lower than any vowel's own, with the choral ring
    let plan = plan_song(&phrase(), &opts("enka", None, 0.0));
    for g in vowel_gestures(&plan.gestures, &VOWELS) {
        assert!((g.targets.get(ArticKey::Larynx).unwrap() + 0.2).abs() < 1e-9 && g.targets.get(ArticKey::Epilarynx) == Some(0.6), "enka /{}/", g.label_str());
    }
    // pop takes each vowel's own larynx 0.8 of the way to rest and kayo half-way, so the vowels keep their order
    let plain = plan_song(&phrase(), &opts("", None, 0.0));
    let (kayo, pop) = (plan_song(&phrase(), &opts("kayo", None, 0.0)), plan_song(&phrase(), &opts("pop", None, 0.0)));
    for ((a, k), p) in vowel_gestures(&plain.gestures, &VOWELS).iter().zip(vowel_gestures(&kayo.gestures, &VOWELS)).zip(vowel_gestures(&pop.gestures, &VOWELS)) {
        let own = a.targets.get(ArticKey::Larynx).unwrap();
        assert!((k.targets.get(ArticKey::Larynx).unwrap() - 0.5 * own).abs() < 1e-9, "kayo /{}/", k.label_str());
        assert!((p.targets.get(ArticKey::Larynx).unwrap() - 0.2 * own).abs() < 1e-9, "pop /{}/", p.label_str());
        assert_eq!(k.targets.get(ArticKey::Epilarynx), Some(0.65));
        assert_eq!(p.targets.get(ArticKey::Epilarynx), Some(0.65));
    }
}

#[test]
fn nasal_opens_the_port_on_the_vowels_and_a_style_alone_does_not() {
    let velum_on_vowels = |o: &SongOptions| -> Vec<f64> {
        let plan = plan_song(&phrase(), o);
        let vowels: Vec<(f64, f64)> = vowel_gestures(&plan.gestures, &VOWELS).iter().map(|g| (g.t0, g.t1)).collect();
        // velum gestures over a vowel's span ("m" and "n" have their own, before the vowel)
        plan.gestures.iter().filter(|g| g.label_str() == "velum" && vowels.iter().any(|(a, b)| (g.t0 - a).abs() < 1e-9 && g.t1 >= *b - 1e-9)).filter_map(|g| g.targets.get(ArticKey::Velum)).collect()
    };
    assert!(velum_on_vowels(&opts("classical", None, 0.0)).is_empty());
    assert!(velum_on_vowels(&opts("", None, 0.0)).is_empty());
    for style in ["", "choral"] {
        let ports = velum_on_vowels(&opts(style, None, 1.0));
        assert_eq!(ports.len(), 7, "{style}");
        assert!(ports.iter().all(|p| (p - 0.1).abs() < 1e-9));
        assert!(velum_on_vowels(&opts(style, None, 0.5)).iter().all(|p| (p - 0.05).abs() < 1e-9));
    }
    // and the port really opens: the velum's own gesture (strength 4) is not halved as a vowel's
    // key would be (the velum blends bounded)
    let plan = plan_song(&[SungNote { midi: 57.0, beats: 2.0, syl: syl("", "a", true) }], &SongOptions { body: "male".into(), bpm: 60.0, t0: 0.5, nasal: 1.0, ..Default::default() });
    let mut v = HumanVoice::new(48000.0, BodyName::Male.body(), 2);
    v.schedule(&plan.gestures);
    let mut x = vec![0.0f32; 48000];
    for chunk in x.chunks_mut(128) {
        v.render(chunk);
    }
    let port = v.artic.x.velum;
    assert!(port > 0.08 && port < 0.12, "velum port mid-vowel {port}");
}

/// RMS of a phrase sung at `fs` by `body` (the oversampling a device at that rate gets)
fn sung_rms(o: &SongOptions, fs: f64, body: BodyName) -> f64 {
    let o = SongOptions { body: body.as_str().into(), ..o.clone() };
    let plan = plan_song(&phrase(), &o);
    let mut v = HumanVoice::new(fs, body.body(), oversample_for(fs));
    v.set_source(&SourcePatch { f0: Some(220.0), voiced: Some(true), pressure: Some(9.0), tension: Some(0.55), ..Default::default() });
    v.output_gain *= 0.25;
    v.schedule(&plan.gestures);
    let mut out = vec![0.0f32; (fs * (plan.end + 0.2)) as usize];
    for chunk in out.chunks_mut(128) {
        v.render(chunk);
    }
    assert!(out.iter().all(|x| x.is_finite()), "{} {body:?} at {fs} Hz went NaN", o.style);
    let a = (0.6 * fs) as usize;
    (out[a..].iter().map(|&x| (x as f64) * (x as f64)).sum::<f64>() / (out.len() - a) as f64).sqrt()
}

#[test]
fn the_voice_holds_in_every_posture() {
    for body in [BodyName::Male, BodyName::Female, BodyName::Child] {
        for fs in [48000.0, 16000.0] {
            let plain = sung_rms(&opts("", None, 0.0), fs, body);
            assert!(plain > 1e-3, "{body:?} at {fs} Hz: plain RMS {plain}");
            for (style, nasal) in [("choral", 0.0), ("classical", 0.0), ("pop", 0.0), ("kayo", 0.0), ("enka", 0.0), ("choral", 1.0)] {
                let rms = sung_rms(&opts(style, None, nasal), fs, body);
                println!("{body:?} {fs} Hz {style} nasal {nasal}: RMS {rms:.4} (plain {plain:.4})");
                assert!(rms > 0.5 * plain && rms < 2.0 * plain, "{style} {body:?} at {fs} Hz: RMS {rms:.4}, plain {plain:.4}");
            }
        }
    }
}

#[test]
fn a_held_live_note_sings_the_tunes_posture() {
    let s = syl("k", "a", true);
    let live = |style: &str| plan_note_on(&s, 57.0, &NoteOnOptions { body: "male".into(), vibrato: 30.0, tag: 2.0, openness: 1.0, style: style.into(), nasal: 1.0, ..Default::default() });
    let tune = |style: &str| plan_song(&[SungNote { midi: 57.0, beats: 2.0, syl: s.clone() }], &SongOptions { body: "male".into(), bpm: 60.0, t0: 0.5, openness: 1.0, style: style.into(), nasal: 1.0, ..Default::default() }).gestures;
    for style in ["choral", "classical", "pop", "kayo", "enka"] {
        let (l, t) = (live(style), tune(style));
        let (lv, tv) = (vowel_gestures(&l, &["a"]), vowel_gestures(&t, &["a"]));
        assert_eq!(format!("{:?}", lv[0].targets), format!("{:?}", tv[0].targets), "{style}");
        let port = |gs: &[Gesture]| gs.iter().filter(|g| g.label_str() == "velum").filter_map(|g| g.targets.get(ArticKey::Velum)).collect::<Vec<_>>();
        assert_eq!(port(&l), vec![0.1], "{style}");
        assert_eq!(port(&t), vec![0.1], "{style}");
    }
    // no options: the spoken vowel, as before
    let plain = plan_note_on(&s, 57.0, &NoteOnOptions { body: "male".into(), vibrato: 30.0, tag: 2.0, ..Default::default() });
    assert!(vowel_gestures(&plain, &["a"])[0].targets.get(ArticKey::Epilarynx).is_none());
}

#[test]
fn the_ring_is_where_singers_have_it() {
    // At the spoken tube's length his ring was at 3.5 kHz and hers at 3.7-4.2. Nine women's and eleven men's long
    // notes (VocalSet) have it at 3.0-3.5 and 2.5-3.2 kHz (hill-climb log, "twenty singers").
    use chimera::anatomy::human::BodyMix;
    let solo = style_posture("solo", 0.9, 0.0).unwrap();
    for (name, body, range) in [("female", BodyMix::FEMALE, 3300.0..3850.0), ("male", BodyMix::MALE, 2650.0..3250.0)] {
        for v in ["u", "ɯ", "o", "a", "i", "e"] {
            let f4 = |ring: bool| {
                let mut p = sung_vowel_artic(v, body, 0.65).unwrap();
                solo.apply(&mut p);
                if !ring {
                    p.set(ArticKey::Epilarynx, 0.0);
                }
                let mut a = p.apply_to(&NEUTRAL);
                let tip = rest_tip(a.jaw, a.tb_x, a.tb_y);
                (a.tt_x, a.tt_y) = (tip.x, tip.y);
                let mut air = HumanAirway::new(96000.0, body.body());
                air.apply(&a, 0.0);
                let freqs: Vec<f64> = (0..600).map(|i| 100.0 + 10.0 * i as f64).collect();
                let tf = transfer_function(&air.net.linear_elements(), air.pharynx.first_node(), &freqs, &[air.glottis_port]);
                find_peaks(&freqs, &tf.mag, 150.0).iter().map(|p| p.freq.round()).collect::<Vec<_>>()
            };
            let (sung, plain) = (f4(true), f4(false));
            println!("{name} /{v}/ {sung:?} (no ring {plain:?})");
            assert!(range.contains(&sung[3]), "{name} /{v}/: F4 {:.0} Hz", sung[3]);
        }
    }
}

#[test]
fn partial_posture_keeps_live_ring_on_the_key_and_in_a_song() {
    let syl = syl("", "a", true);
    let note = SungNote { midi: 57.0, beats: 2.0, syl: syl.clone() };
    let fs = 16000.0;
    for posture in [0.0, 0.01, 0.5, 1.0] {
        let live = plan_note_on(&syl, note.midi, &NoteOnOptions {
            body: "male".into(), style: "solo".into(), posture: Some(posture), tag: 20.0, ..Default::default()
        });
        let song = plan_song(std::slice::from_ref(&note), &opts("solo", Some(posture), 0.0));
        for (gestures, tissue) in [(&live, 0.0), (&song.gestures, 1.0)] {
            let mut v = HumanVoice::new(fs, BodyName::Male.body(), oversample_for(fs));
            v.set_source(&SourcePatch { natural: Some(1.0), tissue: Some(tissue), ..SourcePatch::NONE });
            v.schedule(gestures);
            // Same held vowel, with a manual edit and no replanning.
            for (ring, frames) in [(0.7, 14400), (0.85, 6400)] {
                v.set_articulation(&ArticPatch::default().with(ArticKey::Epilarynx, ring), None);
                v.render(&mut vec![0.0; frames]);
                let expected = ring + (0.76 - ring) * posture / 1.05;
                let actual = v.artic.x.epilarynx;
                assert!((actual - expected).abs() < 1e-4, "Tissue {tissue}, Ring {ring}, Posture {posture}: {actual} vs {expected}");
            }
        }
    }
}
