//! End-to-end tests of the sung score, the fold pair and the airway together.
use chimera::airway::frequency::{find_peaks, transfer_function};
use chimera::anatomy::human::BodyMix;
use chimera::engine::Engine;
use chimera::phonetics::english::EnglishG2P;
use chimera::phonetics::sing::{SongOptions, SungNote, midi_to_hz, plan_song, singer_preset};
use chimera::phonetics::syllables::lyrics_to_syllables;
use chimera::voice::human_voice::SourcePatch;

fn sung(text: &str, midi: f64, t0: f64, beats: f64) -> Engine {
    let body = BodyMix::FEMALE;
    let s = singer_preset("solo");
    let notes: Vec<_> =
        lyrics_to_syllables(text, &EnglishG2P::new()).into_iter().map(|syl| SungNote { midi, beats, syl }).collect();
    let plan = plan_song(
        &notes,
        &SongOptions {
            body,
            bpm: 60.0,
            t0,
            style: "solo".into(),
            natural: s.natural,
            support: s.support,
            openness: s.openness,
            posture: Some(s.posture),
            register: s.register,
            pitch_adapt: s.pitch_adapt,
            lungs: s.lungs,
            ..Default::default()
        },
    );
    let mut e = Engine::new(48000.0);
    e.set_body(body);
    e.set_source(&SourcePatch {
        f0: Some(midi_to_hz(midi)),
        tissue: Some(1.0),
        pressure: Some(8.2),
        tension: Some(0.56),
        natural: Some(s.natural),
        lungs: Some(s.lungs),
        lung_support: Some(s.support),
        raw: Some(s.raw),
        strain: Some(s.strain),
        ..SourcePatch::NONE
    });
    e.schedule(&plan.gestures, 0.0, false);
    e
}

// Measure the actual tract independently of which harmonics happen to
// sample its resonances. In particular the radiated peak can just be F0.
fn resonances(mut e: Engine, ms: usize) -> (f64, f64) {
    let mut sound = vec![0.0; 48 * ms];
    e.render(&mut sound);
    let v = e.voice();
    assert!(v.glottis.tissue_state().voicing > 0.9);
    let air = &v.airway;
    let freqs: Vec<_> = (0..400).map(|i| 50.0 + 10.0 * i as f64).collect();
    let tf = transfer_function(&air.net.linear_elements(), air.pharynx.first_node(), &freqs, &[air.glottis_port]);
    let peaks = find_peaks(&freqs, &tf.mag, 150.0);
    (peaks[0].freq, peaks[1].freq)
}

#[test]
fn high_japanese_close_and_mid_vowels_keep_distinct_resonances() {
    // Jaw opening at C5 put the first two resonances of い and え
    // within 19 and 55 Hz, and the first of う and お within 3 Hz.
    for (close, mid) in [("い", "え"), ("う", "お")] {
        let a = resonances(sung(close, 72.0, 0.06, 1.5), 650);
        let b = resonances(sung(mid, 72.0, 0.06, 1.5), 650);
        assert!(b.0 - a.0 > 55.0 && a.1 - b.1 > 120.0, "{close} {a:?}, {mid} {b:?}");
    }
}

#[test]
fn the_tongue_still_approaches_the_palate_after_i() {
    // A reduced intervocalic [j] can be more open than the preceding
    // い. Just before the second beat the two paths used to coincide
    // in F1 (a difference of only 12 Hz).
    let glide = resonances(sung("にゆ", 62.0, 0.2, 0.36), 545);
    let plain = resonances(sung("にう", 62.0, 0.2, 0.36), 545);
    assert!(plain.0 - glide.0 > 45.0 && glide.1 - plain.1 > 150.0, "{glide:?} {plain:?}");
}

#[test]
fn a_soft_u_does_not_acquire_a_fricative_of_its_own() {
    use chimera::analysis::fft::{Fft, hann};
    use chimera::anatomy::human::BodyTraits;

    // A narrow back vowel and an airy onset used to excite the wall
    // jet as strongly as ふ. Compare 3–9 kHz at the entry, keeping the
    // singer, pressure, note and う itself the same.
    let body = BodyMix {
        traits: BodyTraits {
            size: 1.01,
            throat: 1.03,
            sinuses: 0.45,
            folds: 1.01,
            thickness: 0.93,
            tube: 1.05,
            fossa: 1.1,
            take: 23.0,
            ..Default::default()
        },
        ..BodyMix::FEMALE
    };
    let start = |text| {
        let s = singer_preset("pop");
        let syl = lyrics_to_syllables(text, &EnglishG2P::new()).remove(0);
        let plan = plan_song(
            &[SungNote { midi: 59.0, beats: 1.2, syl }],
            &SongOptions {
                body,
                t0: 0.38,
                bpm: 100.0,
                style: "pop".into(),
                natural: 1.0,
                support: 0.83,
                openness: 0.37,
                posture: Some(0.67),
                register: 0.35,
                pitch_adapt: 0.65,
                lungs: 1.0,
                accent: 0.21,
                meter: 4.0,
                bar_pos: 3.5,
                ..Default::default()
            },
        );
        let mut e = Engine::new(48000.0);
        e.set_body(body);
        e.set_source(&SourcePatch {
            tissue: Some(1.0),
            natural: Some(1.0),
            f0: Some(midi_to_hz(59.0)),
            pressure: Some(7.9),
            onset: Some(-0.23),
            breathiness: Some(0.31),
            roughness: Some(0.12),
            tension: Some(0.42),
            brightness: Some(0.15),
            chest: Some(0.21),
            cheeks: Some(0.23),
            lungs: Some(1.0),
            lung_support: Some(0.83),
            inhale: Some(0.075),
            raw: Some(0.22),
            strain: Some(s.strain),
            ..SourcePatch::NONE
        });
        e.schedule(&plan.gestures, 0.0, false);
        let mut signal = vec![0.0; 48 * 700];
        e.render(&mut signal);
        assert!(e.voice().glottis.tissue_state().voicing > 0.95);
        let fft = Fft::new(8192);
        let mut re = vec![0.0; fft.n];
        let mut im = vec![0.0; fft.n];
        let entry = &signal[48 * 285..48 * 430];
        for ((x, &sample), w) in re.iter_mut().zip(entry).zip(hann(entry.len())) {
            *x = f64::from(sample) * w;
        }
        fft.transform(&mut re, &mut im);
        (fft.n / 16..3 * fft.n / 16).map(|i| re[i] * re[i] + im[i] * im[i]).sum::<f64>()
    };
    let (vowel, fricative) = (start("う"), start("ふ"));
    assert!(fricative > vowel * 4.0, "3–9 kHz energy in う {vowel}, ふ {fricative}");
}

#[test]
fn a_sung_tap_touches_the_ridge_but_does_not_hold_it_like_a_stop() {
    // In "しろい", the tap was staying on the shared /d/ closure
    // target. Check the actual tract, not the length of the gesture.
    for pitch in [61.0, 68.0] {
        let closure = |word| {
            let mut e = sung(word, pitch, 0.30, 0.28);
            e.render(&mut vec![0.; 48 * 510]);
            let mut closed = 0;
            let mut last_closed = 0;
            for ms in 510..640 {
                e.render(&mut [0.0; 48]);
                let v = e.voice();
                if v.airway.or_areas.iter().any(|&a| a <= 0.001) {
                    closed += 1;
                    last_closed = ms;
                }
            }
            assert!(e.voice().glottis.tissue_state().voicing > 0.9);
            (closed, last_closed)
        };
        let (tap, last) = closure("しろい");
        let (stop, _) = closure("しどい");
        assert!((1..=20).contains(&tap) && last <= 575, "{pitch}: {tap} ms ending at {last}");
        assert!(stop > 30, "the stop lost its closure at {pitch}");
    }
}
#[test]
fn voiced_fricatives_between_sung_vowels_keep_the_fold_cycle() {
    // Abducting the entire edge for a voiced continuant broke up
    // the phrase. Keep the consonant's air and the following vowel.
    for (text, voiced) in [("あがあ", true), ("あばあ", true), ("あじあ", true), ("あしあ", false), ("あはあ", false)] {
        let mut e = sung(text, 60.0, 0.3, 0.3);
        e.render(&mut vec![0.0; 48 * 470]);
        let before = e.voice().glottis.params.posterior;
        let mut behind = before;
        let mut untracked = 0;
        let mut opening = 0.0_f64;
        for _ in 0..200 {
            e.render(&mut [0.0; 48]);
            let g = &e.voice().glottis;
            opening = opening.max(g.params.abduction);
            behind = behind.max(g.params.posterior);
            if g.tissue_state().hz == 0.0 {
                untracked += 1;
            }
        }
        assert!(opening > 0.06, "{text} did not open the glottis");
        if voiced {
            assert!(behind > before + 0.015, "{text} lost the back gap");
            assert!(untracked < 15, "{text} lost {untracked} ms");
        } else {
            assert_eq!(behind, before, "{text} acquired a back gap");
            if text == "あしあ" {
                assert!(untracked > 50, "{text} lost only {untracked} ms");
            }
        }
    }
}

#[test]
fn the_singers_walls_follow_the_net_flow_at_every_block_size() {
    use chimera::voice::human_voice::LUNG_RECOIL_REST;
    let run = |n, abdomen, tissue, natural, lungs| {
        let mut e = sung("あがう", 61.0, 0.12, 0.6);
        e.set_source(&SourcePatch {
            abdomen: Some(abdomen), tissue: Some(tissue), natural: Some(natural), lungs: Some(lungs),
            ..SourcePatch::NONE
        });
        let mut audio = vec![0.0; 48000];
        let mut rib = 0.0_f64;
        for buf in audio.chunks_mut(n) {
            e.render(buf);
            let v = e.voice();
            let motion = v.breath_motion();
            if tissue * natural * lungs == 0.0 {
                assert_eq!(motion, [0.0; 4]);
            } else {
                assert!((motion[0] + motion[1] + LUNG_RECOIL_REST - v.lung_volume()).abs() < 1e-12);
                rib = rib.max(motion[0]);
            }
        }
        assert!(audio.iter().all(|v| v.is_finite()));
        assert!(audio.iter().any(|v| v.abs() > 0.001));
        (audio, rib)
    };
    let (reference, ribs) = run(128, 0.14, 1.0, 1.0, 1.0);
    assert!(reference == run(1777, 0.14, 1.0, 1.0, 1.0).0);
    let (other, less) = run(191, 0.55, 1.0, 1.0, 1.0);
    assert!(reference != other && ribs > less + 0.10);
    for (tissue, natural, lungs) in [(0.0, 1.0, 1.0), (1.0, 0.0, 1.0), (1.0, 1.0, 0.0)] {
        assert!(run(64, 0.14, tissue, natural, lungs) == run(555, 0.55, tissue, natural, lungs));
    }
}

#[test]
fn a_downward_interval_recruits_the_abdominal_side_while_air_is_leaving() {
    let style = singer_preset("solo");
    let syllable = lyrics_to_syllables("あ", &EnglishG2P::new()).remove(0);
    let notes = [60.0, 67.0, 60.0].map(|midi| SungNote { midi, beats: 0.8, syl: syllable.clone() });
    let plan = plan_song(&notes, &SongOptions {
        bpm: 60.0, t0: 0.1, style: "solo".into(), natural: style.natural, support: style.support,
        lungs: 1.0, ..Default::default()
    });
    let mut e = Engine::new(48000.0);
    e.set_source(&SourcePatch {
        tissue: Some(1.0), pressure: Some(8.0), lungs: Some(1.0), natural: Some(1.0),
        lung_support: Some(0.9), ..SourcePatch::NONE
    });
    e.schedule(&plan.gestures, 0.0, false);
    let (mut up, mut down, mut counter) = (0.0_f64, 0.0_f64, 0);
    for i in 0..550 {
        let v = e.voice().lung_volume();
        let a = e.voice().breath_motion()[1];
        e.render(&mut [0.0; 192]);
        let [_, abdomen, check, ..] = e.voice().breath_motion();
        if (180..320).contains(&i) {
            up = up.max(check);
        } else if (385..495).contains(&i) {
            down = down.max(check);
            if check > 0.1 && abdomen > a && e.voice().lung_volume() < v {
                counter += 1;
            }
        }
    }
    assert!(up < 0.01 && down > 0.5 && counter >= 3, "{up}, {down}, opposite motions: {counter}");
}
