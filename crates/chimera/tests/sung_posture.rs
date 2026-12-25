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
    assert_eq!(half, SungPosture { larynx: full.larynx, pull: 0.5 * full.pull, root: 0.5 * full.root, epilarynx: 0.5 * full.epilarynx, velum: 0.0 });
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

/// Each preset against the plain sung vowel (openness 1), adult male, transfer function. Measured:
/// choral the ring band +3.9..+7.8 dB, F4 3.30-3.53 kHz, F1 −1..−6 %, F2 −1..−4 %;
/// classical +9.1..+11.1 dB, F4 2.97-3.14 kHz, F3 2.11-2.51 kHz, F1 −3..−8 %, F2 −1..−6 %;
/// kayo (what pop was before its larynx rose) +1.1..+1.5 dB, F4 down 40-160 Hz, F1 and F2 within 1 %;
/// pop (the larynx 0.4 of the way to +0.6) +0.7..+1.3 dB, F4 −143..+2 Hz, F1 −0.1..+1.3 %, F2
/// −0.1..+2.2 % (raised, every vowel's F1 and F2 go up a little, /o/'s F2 most);
/// enka +3.0..+6.9 dB, F4 3.32-3.63 kHz, F1 −6.0..−0.1 % (/i/ most), F2 −3.6..−0.2 %.
#[test]
fn each_preset_raises_the_ring_and_keeps_the_vowels() {
    // (style, least ring gain dB, highest F4 Hz, how far F4 may rise Hz, F1 share, F2 share)
    for (style, ring_min, f4_max, f4_rise, f1_share, f2_share) in [("choral", 3.0, 3650.0, 0.0, 0.10, 0.08), ("classical", 7.5, 3300.0, 0.0, 0.10, 0.08), ("pop", 0.5, 4000.0, 20.0, 0.02, 0.03), ("kayo", 0.7, 4000.0, 0.0, 0.02, 0.02), ("enka", 2.5, 3700.0, 0.0, 0.08, 0.05)] {
        let p = style_posture(style, 1.0, 0.0).unwrap();
        for v in VOWELS {
            let plain = sung_vowel_artic(v, "male".into(), 1.0).unwrap();
            let mut sung = plain.clone();
            p.apply(&mut sung, "male".into());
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
    for (style, larynx, epi) in [("choral", -0.4, 0.6), ("classical", -0.8, 0.85)] {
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
    // kayo keeps each vowel's own larynx; pop raises each 0.4 of the way to +0.6, so the vowels
    // keep their own order (+0.06..+0.8 becomes +0.28..+0.72)
    let plain = plan_song(&phrase(), &opts("", None, 0.0));
    let (kayo, pop) = (plan_song(&phrase(), &opts("kayo", None, 0.0)), plan_song(&phrase(), &opts("pop", None, 0.0)));
    for ((a, k), p) in vowel_gestures(&plain.gestures, &VOWELS).iter().zip(vowel_gestures(&kayo.gestures, &VOWELS)).zip(vowel_gestures(&pop.gestures, &VOWELS)) {
        let own = a.targets.get(ArticKey::Larynx).unwrap();
        assert_eq!(k.targets.get(ArticKey::Larynx), Some(own));
        assert!((p.targets.get(ArticKey::Larynx).unwrap() - (own + 0.4 * (0.6 - own))).abs() < 1e-9, "pop /{}/", p.label_str());
        assert_eq!(k.targets.get(ArticKey::Epilarynx), Some(0.45));
        assert_eq!(p.targets.get(ArticKey::Epilarynx), Some(0.45));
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
fn a_womans_ring_is_where_a_singers_is() {
    // The tube above her folds is shorter: narrowed as a man's it rang near 4.2 kHz, and every vowel had a hole
    // at 3.4-4 kHz, where the singer it was measured against has her ring (hill-climb log, "a muffled woman").
    use chimera::anatomy::human::{BodyMix, BodyTraits};
    use chimera::phonetics::planner::ring_epilarynx;
    let solo = style_posture("solo", 0.9, 0.0).unwrap();
    for v in ["u", "ɯ", "o", "a", "i"] {
        let mut p = sung_vowel_artic(v, BodyMix::FEMALE, 0.65).unwrap();
        solo.apply(&mut p, BodyMix::FEMALE);
        let mut a = p.apply_to(&NEUTRAL);
        let tip = rest_tip(a.jaw, a.tb_x, a.tb_y);
        (a.tt_x, a.tt_y) = (tip.x, tip.y);
        let mut air = HumanAirway::new(96000.0, BodyMix::FEMALE.body());
        air.apply(&a, 0.0);
        let freqs: Vec<f64> = (0..600).map(|i| 100.0 + 10.0 * i as f64).collect();
        let tf = transfer_function(&air.net.linear_elements(), air.pharynx.first_node(), &freqs, &[air.glottis_port]);
        let f4 = find_peaks(&freqs, &tf.mag, 150.0)[3].freq;
        println!("female /{v}/ F4 {f4:.0} Hz");
        assert!((3300.0..3950.0).contains(&f4), "female /{v}/: F4 {f4:.0} Hz");
    }
    // a man's is his own, a bigger one's too; none stays none, and more is never less
    for e in [0.0, 0.3, 0.684, 1.0] {
        assert_eq!(ring_epilarynx(e, BodyMix::MALE), e);
        assert_eq!(ring_epilarynx(e, BodyMix::MALE.with_traits(BodyTraits { size: 1.2, throat: 1.25, folds: 1.0, sinuses: 0.0 })), e);
    }
    for body in [BodyMix::FEMALE, BodyMix::CHILD, BodyMix::new(0.5, 0.0)] {
        let at: Vec<f64> = (0..=20).map(|i| ring_epilarynx(i as f64 / 20.0, body)).collect();
        assert!(at[0] == 0.0 && at[20] == 1.0 && at.windows(2).all(|w| w[1] >= w[0]), "{body:?}: {at:?}");
    }
}
