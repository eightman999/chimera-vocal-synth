//! Checks for connected Japanese singing through the score planner and the voice.
use chimera::anatomy::human::{BODY_FEMALE, BODY_MALE, HumanBody};
use chimera::control::score::ControlKey;
use chimera::phonetics::japanese::word_syllables;
use chimera::phonetics::sing::{SongOptions, SungNote, plan_song, singer_preset};
use chimera::voice::human_voice::{HumanVoice, SourcePatch};

fn notes(text: &str, pitch: f64, seconds: f64) -> Vec<SungNote> {
    word_syllables(text).into_iter().map(|syl| SungNote { midi: pitch, beats: seconds, syl }).collect()
}

#[test]
fn only_a_linked_single_stop_takes_the_short_release() {
    let plan = |n: &[SungNote], natural| {
        let o = SongOptions { body: "male".into(), bpm: 60., t0: 0.35, natural, ..Default::default() };
        plan_song(n, &o)
    };
    let linked = |n: &[SungNote], natural| plan(n, natural).segments.iter().filter(|s| s.ipa == "t̪").count();
    for text in ["わたし", "あて", "アト", "ｳﾀ"] {
        let mut n = notes(text, 60., 0.3);
        let encoded = serde_json::to_string(&n).unwrap();
        let decoded: Vec<SungNote> = serde_json::from_str(&encoded).unwrap();
        assert_eq!(linked(&decoded, 1.), 1, "{text}");
        assert_eq!(linked(&n, 0.), 0);
        assert_eq!(linked(&n[1..], 1.), 0); // restart after a rest
        n[0].syl.phrase_end = true;
        assert_eq!(linked(&n, 1.), 0);
        n[0].syl.phrase_end = false;
        n[1].syl.onset[0].dur = Some(0.090);
        assert_eq!(linked(&n, 1.), 0);
    }
    for text in ["あった", "ほんとう", "てんき", "あっか", "さんば", "まもない"] {
        let n = notes(text, 60., 0.4);
        let ordinary = plan(&n, 0.);
        assert_eq!(plan(&n, 1.).segments, ordinary.segments, "{text}");
    }
}

#[test]
fn a_space_can_link_but_a_breath_or_long_consonant_cannot() {
    let spreads = |n: &[SungNote], natural, catch_breath| {
        let o = SongOptions { bpm: 60., t0: 0.35, natural, catch_breath, ..Default::default() };
        plan_song(n, &o).gestures.iter().filter(|g| g.label_str() == "voiceless")
            .map(|g| g.targets.get(ControlKey::ABDUCTION).unwrap()).collect::<Vec<_>>()
    };
    let mut n = notes("さ", 60., 4.);
    n.extend(notes("さ", 60., 4.));
    assert_eq!(spreads(&n, 0., 0.), [0.3, 0.3]);
    let half = spreads(&n, 0.5, 0.);
    assert!(half[0] == 0.3 && (half[1] - 0.225).abs() < 1e-8);
    assert_eq!(spreads(&n, 1., 0.), [0.3, 0.15]);
    assert_eq!(spreads(&n, 1., 1.), [0.3, 0.3]);
    for text in ["あっさ", "あんさ"] {
        assert_eq!(spreads(&notes(text, 60., 0.4), 1., 0.), [0.3], "{text}");
    }
}

#[test]
fn a_fast_stop_borrows_time_without_delaying_the_next_beat() {
    let o = SongOptions { body: "female".into(), bpm: 60., t0: 0.35, natural: 1., ..Default::default() };
    let p = plan_song(&notes("あたてとい", 64., 0.125), &o);
    let stops: Vec<_> = p.segments.iter().filter(|s| s.ipa == "t̪").collect();
    assert_eq!(stops.len(), 3);
    for (k, s) in stops.iter().enumerate() {
        let beat = o.t0 + (k + 1) as f64 * 0.125;
        assert!(s.t0 >= beat - 0.050001 && s.t1 < beat && s.t1 > beat - 0.018);
    }
    let last = p.segments.iter().find(|s| s.ipa == "i\u{31d}").unwrap();
    assert!((last.t0 - (o.t0 + 0.5)).abs() < 1e-8);
}

/// 女の子's がれて(い)る and 一詩人's よ(い)し: with whole consonants a sixteenth had 20-60 ms of vowel, its pitch a semitone
/// toward the next note's and its い voiceless.
#[test]
fn a_sixteenth_keeps_its_vowel() {
    for natural in [0.5, 1.] {
        let o = SongOptions { body: "male".into(), bpm: 60., t0: 0.35, natural, ..Default::default() };
        for text in ["あしかるをしく", "んくちきゃひび"] {
            let p = plan_song(&notes(text, 60., 0.125), &o);
            let vowels: Vec<f64> = p.segments.iter().filter(|s| s.kind == "vowel").map(|s| s.t1 - s.t0).collect();
            assert!(vowels.len() >= 5 && vowels.iter().all(|v| *v > 0.066), "{natural} {text}: {vowels:.3?}");
        }
    }
}

const FS: f64 = 48000.;
const START: f64 = 0.35;
const SINGERS: [(&str, HumanBody, f64); 2] = [("male", BODY_MALE, 55.), ("female", BODY_FEMALE, 64.)];

fn sing(name: &str, body: HumanBody, n: &[SungNote], duration: f64) -> Vec<f32> {
    let preset = singer_preset("solo");
    let o = SongOptions {
        body: name.into(), bpm: 60., t0: START, style: "solo".into(), meter: 4.,
        natural: preset.natural, support: preset.support, openness: preset.openness,
        posture: Some(preset.posture), accent: preset.accent, pitch_adapt: preset.pitch_adapt,
        register: preset.register, ..Default::default()
    };
    let mut v = HumanVoice::new(FS, body, 2);
    v.set_source(&SourcePatch {
        natural: Some(1.), f0: Some(chimera::math::midi_to_hz(n[0].midi)), tension: Some(0.55),
        pressure: Some(9.), ..Default::default()
    });
    v.schedule(&plan_song(n, &o).gestures);
    let mut samples = vec![0.; (duration * FS) as usize];
    for block in samples.chunks_mut(128) {
        v.render(block);
    }
    samples
}

fn window(x: &[f32], a: f64, b: f64) -> &[f32] {
    &x[(a * FS).round() as usize..(b * FS).round() as usize]
}

fn rms(x: &[f32]) -> f64 {
    (x.iter().map(|&s| (s as f64).powi(2)).sum::<f64>() / x.len() as f64).sqrt()
}

/// Where the voice stops and comes back around あXあ's consonant, in ms from X's beat: the longest time the level
/// under 600 Hz is 12 dB below the vowels'. None: it never is.
fn voice_off(x: &[f32], beat: f64) -> Option<(f64, f64)> {
    // a second-order low-pass, twice
    let w = std::f64::consts::TAU * 600. / FS;
    let (c, a) = (w.cos(), w.sin() / std::f64::consts::SQRT_2);
    let mut y: Vec<f64> = x.iter().map(|&s| s as f64).collect();
    for _ in 0..2 {
        let (mut x1, mut x2, mut y1, mut y2) = (0., 0., 0., 0.);
        for s in y.iter_mut() {
            let out = ((1. - c) / 2. * (*s + 2. * x1 + x2) + 2. * c * y1 - (1. - a) * y2) / (1. + a);
            (x2, x1, y2, y1) = (x1, *s, y1, out);
            *s = out;
        }
    }
    let level = |ms: f64| {
        let at = ((beat + ms / 1000. - 0.006) * FS) as usize;
        10. * (y[at..at + (0.012 * FS) as usize].iter().map(|s| s * s).sum::<f64>() + 1e-12).log10()
    };
    let loudest = |a: i32, b: i32| (a..b).step_by(4).map(|t| level(t as f64)).fold(f64::MIN, f64::max);
    let floor = loudest(-240, -190).min(loudest(90, 140)) - 12.;
    let (mut best, mut from) = (None, None);
    for t in (-190..=120).step_by(2) {
        if level(t as f64) < floor {
            let a = *from.get_or_insert(t);
            if best.is_none_or(|(p, q)| t - a > q - p) {
                best = Some((a, t));
            }
        } else {
            from = None;
        }
    }
    best.map(|(a, b)| (a as f64, b as f64))
}

/// か kept the voice off 118 ms and gave it back 85 ms after the beat, し 158 ms, and が ば stopped it for up to
/// 60 ms, where a Japanese singer's (PJS, 99 songs) stop it 84, 114 and not at all and his vowels start on the beat.
#[test]
fn a_consonant_between_vowels_stops_the_voice_no_longer_than_a_singers() {
    // (the singer's median, and how much longer ours may be)
    let singer = [("か", 84.), ("た", 76.), ("ぱ", 81.), ("さ", 110.), ("し", 114.), ("ち", 110.), ("つ", 112.), ("ふ", 82.), ("は", 0.), ("ら", 0.), ("が", 0.), ("ば", 0.), ("ま", 0.)];
    for (name, body, midi) in SINGERS {
        for (kana, his) in singer {
            let x = sing(name, body, &notes(&format!("あ{kana}あ"), midi, 0.45), 1.5);
            let off = voice_off(&x, START + 0.45);
            println!("{name} {kana} {off:?}, the singer's {his} ms");
            let (a, b) = off.unwrap_or((0., 0.));
            // (ら is a tap by the user's choice, so it does shut for a moment)
            let more = if his > 0. { 28. } else if kana == "ら" { 20. } else { 8. };
            assert!(b - a <= his + more, "{name} {kana}: off for {} ms, his {his}", b - a);
            assert!(b <= 10., "{name} {kana}: back {b} ms after the beat");
            assert!(his == 0. || b - a > 0.5 * his, "{name} {kana}: the voice runs through it");
        }
    }
}

#[test]
fn a_medial_t_releases_without_a_spike_over_the_vowel() {
    for (name, body, midi) in SINGERS {
        let mut n = notes("わたし", midi, 0.34);
        n[1].beats = 0.51;
        let x = sing(name, body, &n, 1.0);
        let t = START + 0.34;
        let vowel = rms(window(&x, t + 0.044, t + 0.106));
        // First differences emphasise the short, bright release. Find the
        // strongest 3 ms rather than diluting it with the silent closure.
        let burst = window(&x, t - 0.096, t + 0.018).chunks_exact(144).map(|chunk| {
            (chunk.windows(2).map(|w| ((w[1] - w[0]) as f64).powi(2)).sum::<f64>() / 143.).sqrt()
        }).fold(0., f64::max);
        let level = 20. * (burst / vowel).log10();
        assert!(vowel > 0.01 && (-25.0..-3.0).contains(&level), "{name} {level} dB");
    }
}

#[test]
fn repeated_sibilants_stay_audible_without_covering_the_vowel() {
    for (name, body, midi) in SINGERS {
        let mut n = notes("さくらさくら", midi, 0.54);
        n[2].beats *= 2.;
        n[5].beats *= 2.;
        let x = sing(name, body, &n, 3.0);
        let ratios = [START, START + 4. * 0.54].map(|t| {
            let vowel = rms(window(&x, t + 0.15, t + 0.35));
            assert!(vowel > 0.01);
            20. * (rms(window(&x, t - 0.08, t - 0.02)) / vowel).log10()
        });
        assert!(ratios.iter().all(|r| (-24.0..-5.0).contains(r)), "{name} {ratios:?}");
        assert!((ratios[1] - ratios[0]).abs() < 8., "{name} {ratios:?}");
    }
}
