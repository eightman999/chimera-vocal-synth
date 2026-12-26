//! How loud a sung consonant is, and where in the spectrum, against a singer's (PJS: one man, 99 songs), and what
//! tells a man's voice from a woman's at the same note. "The consonants may be too strong" and "hardly any
//! difference between the sexes" were both right: hill-climb log, "The consonants stick out".
use chimera::analysis::fft::{Fft, hann, power_spectrum_db};
use chimera::anatomy::human::{BODY_FEMALE, BODY_MALE, HumanBody};
use chimera::phonetics::japanese::word_syllables;
use chimera::phonetics::sing::{SongOptions, SungNote, plan_song, singer_preset};
use chimera::voice::human_voice::{HumanVoice, SourcePatch};

const FS: f64 = 48000.;
const T0: f64 = 0.35;
const NOTE: f64 = 0.45;
const MAN: (&str, HumanBody, f64) = ("male", BODY_MALE, 53.);
const WOMAN: (&str, HumanBody, f64) = ("female", BODY_FEMALE, 62.);

/// `text` in the pop style, a note a kana: the sound, and where its second sound lies (a consonant after あ)
fn sing_and_find((name, body, midi): (&str, HumanBody, f64), text: &str) -> (Vec<f64>, f64, f64) {
    let p = singer_preset("pop");
    let n: Vec<SungNote> = word_syllables(text).into_iter().map(|syl| SungNote { midi, beats: NOTE, syl }).collect();
    let o = SongOptions {
        body: name.into(), bpm: 60., t0: T0, style: "pop".into(), meter: 4., natural: p.natural, support: p.support, openness: p.openness,
        posture: Some(p.posture), accent: p.accent, pitch_adapt: p.pitch_adapt, register: p.register, ..Default::default()
    };
    let mut v = HumanVoice::new(FS, body, 2);
    v.set_source(&SourcePatch { natural: Some(1.), f0: Some(chimera::math::midi_to_hz(midi)), ..Default::default() });
    let plan = plan_song(&n, &o);
    v.schedule(&plan.gestures);
    let mut out = vec![0f32; ((T0 + NOTE * n.len() as f64) * FS) as usize];
    out.chunks_mut(128).for_each(|b| v.render(b));
    let c = plan.segments.get(1).map_or((0., 0.), |s| (s.t0, s.t1));
    (out.into_iter().map(f64::from).collect(), c.0, c.1)
}

fn sing(who: (&str, HumanBody, f64), text: &str) -> Vec<f64> {
    sing_and_find(who, text).0
}

/// The level (dB) of lo..hi Hz in the `ms` centred on t
fn band(x: &[f64], t: f64, ms: f64, lo: f64, hi: f64) -> f64 {
    let n = (ms / 1000. * FS) as usize;
    let fft = Fft::new(8192);
    let at = ((t * FS) as usize).saturating_sub(n / 2);
    let db = power_spectrum_db(&x[at..at + n], &fft, &hann(n));
    let hz = FS / 8192.;
    10. * db[(lo / hz) as usize..(hi / hz) as usize].iter().map(|d| 10f64.powf(d / 10.)).sum::<f64>().log10() - 10. * (n as f64).log10()
}

/// The loudest 12 ms of lo..hi Hz between a and b (s)
fn loudest(x: &[f64], a: f64, b: f64, lo: f64, hi: f64) -> f64 {
    (0..).map(|i| a + 0.003 * i as f64).take_while(|t| *t < b).map(|t| band(x, t, 12., lo, hi)).fold(f64::MIN, f64::max)
}

const BEAT: f64 = T0 + NOTE;

/// The loudest moment of a consonant's middle against the vowel after it (150 Hz-12 kHz, dB), the singer's measured
/// the same way. To the ear (BS.1770's weighting) さ し つ ち じ stood at -2 3 -2 3 3 dB where his are at -4 -1 2 1 -2, and ら や
/// わ 5-8 under his; with less hiss they are at -6 0 -4 0 -5, and nearer his.
#[test]
fn a_consonant_is_about_as_loud_as_a_singers() {
    for who in [MAN, WOMAN] {
        for (kana, his) in [("さ", -3.7), ("し", -0.8), ("つ", -2.8), ("ち", 2.1), ("じ", -2.0), ("ら", 0.1), ("や", 0.6), ("わ", -0.5)] {
            let (x, a, b) = sing_and_find(who, &format!("あ{kana}あ"));
            let vowel = band(&x, BEAT + 0.09, 100., 150., 12000.);
            let q = 0.25 * (b - a);
            let c = loudest(&x, a + q, b - q + 0.003, 150., 12000.) - vowel;
            println!("{} {kana}: {c:.1} dB re the vowel, his {his}", who.0);
            assert!((his - 10. ..his + 4.).contains(&c), "{} {kana}: {c:.1} dB re the vowel, his {his}", who.0);
        }
    }
}

/// た and か had an [s] in front of them, 30 ms before the closure, as loud at 3 kHz as the vowel: the folds parted while
/// the tongue was still closing, and blew through it.
#[test]
fn a_stop_closes_without_a_hiss() {
    for who in [MAN, WOMAN] {
        for kana in ["た", "か", "と", "こ"] {
            let x = sing(who, &format!("あ{kana}あ"));
            let vowel = band(&x, BEAT - 0.2, 60., 2500., 8000.);
            let hiss = loudest(&x, BEAT - 0.075, BEAT - 0.032, 2500., 8000.) - vowel;
            println!("{} {kana}: {hiss:.1} dB re the vowel before it", who.0);
            assert!(hiss < -8., "{} {kana}: {hiss:.1}", who.0);
        }
    }
}

/// A velar burst is one peak near the second and third formants (1.2-3 kHz), an alveolar one's is over 4 kHz: that is what
/// tells か from た. か's jet struck the teeth and not the palate it runs along.
#[test]
fn a_velar_burst_is_lower_than_an_alveolar_one() {
    let tilt = |who, kana: &str| {
        let x = sing(who, &format!("あ{kana}あ"));
        // the burst: the loudest 12 ms over 1 kHz after the closure
        let (t, _) = (0..14).map(|i| BEAT - 0.032 + 0.002 * i as f64).map(|t| (t, band(&x, t, 12., 4000., 10000.))).fold((0., f64::MIN), |m, q| if q.1 > m.1 { q } else { m });
        band(&x, t, 12., 1000., 3200.) - band(&x, t, 12., 4000., 10000.)
    };
    for who in [MAN, WOMAN] {
        let (k, t) = (tilt(who, "か"), tilt(who, "た"));
        println!("{}: 1-3.2 kHz over 4-10: か {k:.1}, た {t:.1} dB", who.0);
        assert!(k > t + 14. && k > -3., "{} か {k:.1} た {t:.1}", who.0);
    }
}

/// じ between vowels stopped the voice (30 dB down) where the singer sings through it (13); his ら dips 6-8, や 2 and わ 5.
#[test]
fn the_voice_goes_on_through_a_voiced_fricative() {
    for who in [MAN, WOMAN] {
        for (kana, most) in [("じ", 14.), ("ら", 9.), ("や", 7.), ("わ", 6.)] {
            let (x, a, b) = sing_and_find(who, &format!("あ{kana}あ"));
            let vowel = band(&x, BEAT + 0.09, 100., 150., 12000.);
            let dip = vowel - (0..).map(|i| a + 0.003 * i as f64).take_while(|t| *t < b).map(|t| band(&x, t, 24., 150., 12000.)).fold(f64::MAX, f64::min);
            println!("{} {kana}: dips {dip:.1} dB", who.0);
            assert!(dip < most, "{} {kana}: dips {dip:.1} dB", who.0);
        }
    }
}

/// The level (dB) of harmonic k of a vowel held at f0
fn harmonic(x: &[f64], f0: f64, k: f64) -> f64 {
    band(x, T0 + 0.25, 80., k * f0 - 0.3 * f0, k * f0 + 0.3 * f0)
}

/// At one note (F4, both can sing it) a woman's first harmonic stands 5-9 dB over her second (VocalSet, nine women) and a
/// man's under his (eleven men). Hers was at 1 dB, a man's folds in a woman's throat.
#[test]
fn a_man_and_a_woman_at_one_note_are_told_apart() {
    let f0 = chimera::math::midi_to_hz(60.);
    let mean = |who: (&'static str, HumanBody, f64)| {
        let d: Vec<f64> = ["あ", "え", "お"].iter().map(|v| sing((who.0, who.1, 60.), &format!("{v}ー"))).map(|x| harmonic(&x, f0, 1.) - harmonic(&x, f0, 2.)).collect();
        d.iter().sum::<f64>() / 3.
    };
    let (m, f) = (mean(MAN), mean(WOMAN));
    println!("H1-H2 at C4: man {m:.1}, woman {f:.1} dB");
    assert!(f - m > 11., "man {m:.1}, woman {f:.1} dB");
}
