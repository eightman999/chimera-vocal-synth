//! The new singer must react to acoustic load even when pressure is well
//! above the voicing threshold. The reference pulse only reacts at the gate.
use chimera::anatomy::human::{ArticKey, BODY_FEMALE};
use chimera::control::score::{ControlKey, Gesture, GestureScore, Targets};
use chimera::engine::Engine;
use chimera::phonetics::japanese::word_syllables;
use chimera::phonetics::sing::{SongOptions, SungNote, auto_breath_points, plan_song};
use chimera::physics::CM_H2O;
use chimera::sources::glottis::ParametricGlottis;
use chimera::voice::human_voice::{HumanVoice, SourcePatch};

#[test]
fn returning_pressure_moves_the_folds_without_losing_the_note() {
    for natural in [0.0, 1.0] {
        let mut steady = ParametricGlottis::new(96000.0);
        steady.params.natural = natural;
        steady.params.f0 = 240.0;
        for _ in 0..9600 {
            steady.next(8.0 * CM_H2O);
        }
        let mut loaded = steady.clone();
        let mut difference = 0.0_f64;
        for i in 0..4800 {
            let a = steady.next(8.0 * CM_H2O);
            let b = loaded.next((8.0 + 2.0 * (std::f64::consts::TAU * i as f64 / 200.0).sin()) * CM_H2O);
            assert_eq!(steady.voicing, loaded.voicing);
            assert_eq!(steady.cycle_phase(), loaded.cycle_phase());
            assert!((0.0..0.5).contains(&b));
            difference = difference.max((a - b).abs());
        }
        if natural == 0.0 {
            assert_eq!(difference, 0.0);
        } else {
            assert!(difference > 0.001, "area difference {difference} cm²");
        }
    }
}

#[test]
fn changing_singer_does_not_jump_the_blend_mid_cycle() {
    let mut g = ParametricGlottis::new(64000.0);
    for target in [1.0, 0.3, 0.0] {
        g.params.natural = target;
        for _ in 0..6400 {
            let before = g.natural_mix();
            g.next(8.0 * CM_H2O);
            assert!((g.natural_mix() - before).abs() < 0.005);
        }
        assert_eq!(g.natural_mix(), target);
    }
}

fn melody(text: &str, pitches: &[f64]) -> Vec<SungNote> {
    word_syllables(text)
        .into_iter()
        .zip(pitches)
        .map(|(syl, &midi)| SungNote { syl, midi, beats: 1.0 })
        .collect()
}

fn options() -> SongOptions {
    SongOptions {
        body: "male".into(),
        bpm: 60.0,
        t0: 0.35,
        style: "solo".into(),
        natural: 1.0,
        support: 1.0,
        ..Default::default()
    }
}

#[test]
fn a_leap_prepares_then_settles_without_moving_syllables_or_crossing_a_breath() {
    let mut notes = melody("あいう", &[57.0, 60.0, 56.0]);
    notes[1].syl.phrase_end = true;
    let o = options();
    let raw = plan_song(&notes, &SongOptions { natural: 0.0, ..options() });
    let p = plan_song(&notes, &o);
    assert_eq!(raw.segments, p.segments);
    assert_eq!(raw.end, p.end);
    assert!(raw.gestures.iter().all(|g| g.label_str() != "intonation"));
    let mut score = GestureScore::new();
    score.add_all(&p.gestures);
    let f = |t| score.blend(ControlKey::F0, o.t0 + t).value;
    assert!((214.0..220.0).contains(&f(0.91)));
    assert!((262.0..270.0).contains(&f(1.062)));
    assert!((f(1.4) - 261.626).abs() < 0.01);
    assert!((f(1.91) - 261.626).abs() < 0.01);
    assert_eq!(score.dropped, 0);
}

#[test]
fn accents_in_a_long_phrase_match_the_short_phrase_scan() {
    let mut note = melody("あ", &[57.0]).remove(0);
    note.beats = 0.125;
    let notes = vec![note; 64];
    let o = SongOptions { natural: 0., support: 0., accent: 1., meter: 2., t0: 0.5, ..options() };
    // Keep only the middle of the passage so neither edge changes a knot.
    let accents = |part: &[SungNote], t0| {
        let plan = plan_song(part, &SongOptions { t0, ..o.clone() });
        plan.gestures.iter()
            .filter(|g| (3.0..6.0).contains(&g.t0))
            .filter_map(|g| Some((g.t0.to_bits(), g.targets.get(ControlKey::BREATH)?.to_bits())))
            .collect::<Vec<_>>()
    };
    let long = accents(&notes, o.t0);
    assert!(long.windows(2).any(|p| p[0].1 != p[1].1));
    assert_eq!(long, accents(&notes[16..48], o.t0 + 2.));
}

#[test]
fn one_sustained_vowel_has_one_pressure_swell_across_a_tie() {
    let mut score = GestureScore::new();
    let p = plan_song(&melody("あー", &[57.0, 57.0]), &options());
    score.add_all(&p.gestures);
    let breath = |t| score.blend(ControlKey::BREATH, 0.35 + t).value;
    assert!(breath(1.0) > breath(0.2) + 0.12);
    assert!(breath(1.0) > breath(1.8) + 0.12);
    assert_eq!(p.gestures.iter().filter(|g| g.label_str() == "intonation").count(), 1);
}

#[test]
fn a_passing_syllable_does_not_take_the_vibrato_of_a_held_note() {
    let peak = |beats| {
        let mut note = melody("あ", &[57.0]);
        note[0].beats = beats;
        let p = plan_song(
            &note,
            &SongOptions {
                vibrato: 35.0,
                vibrato_shape: 1.0,
                ..options()
            },
        );
        p.gestures
            .iter()
            .filter_map(|g| g.targets.get(ControlKey::VIBRATO))
            .fold(0.0, f64::max)
    };
    assert!(peak(1.0) > 25.0);
    assert!(peak(0.4) < peak(1.0) * 0.25);
}

#[test]
fn a_light_catch_keeps_a_short_overrun_connected() {
    // Nine beats at 88 bpm exceeded six seconds by 136 ms. Automatic
    // punctuation then silenced the join between り and あ for ~160 ms.
    let mut notes = melody("ひかりあふれ", &[66., 67., 69., 64., 61., 62.]);
    for (n, b) in notes.iter_mut().zip([1., 1., 2., 1.5, 0.5, 3.]) {
        n.beats = b;
    }
    let mut o = SongOptions { bpm: 88., catch_breath: 0.4, ..options() };
    assert!(auto_breath_points(&notes, &o).is_empty());
    let join = o.t0 + 4.0 * 60.0 / o.bpm;
    let breath = |notes: &[SungNote], o: &SongOptions| {
        let mut score = GestureScore::new();
        score.add_all(&plan_song(notes, o).gestures);
        let b = score.blend(ControlKey::BREATH, join - 0.08);
        b.value * b.weight
    };
    assert!(breath(&notes, &o) > 0.5);
    notes[2].syl.phrase_end = true;
    assert!(breath(&notes, &o) < 0.05);
    notes[2].syl.phrase_end = false;
    o.natural = 0.0;
    assert_eq!(auto_breath_points(&notes, &o), [2]);
    o.natural = 1.0;
    o.catch_breath = 1.0;
    assert_eq!(auto_breath_points(&notes, &o), [2]);
}

#[test]
fn the_pitch_reaches_the_next_vowel_after_the_voices_own_glide() {
    let timings = |natural| {
        let o = SongOptions { natural, support: 0.0, ..options() };
        let p = plan_song(&melody("あい", &[57.0, 64.0]), &o);
        let mut v = HumanVoice::new(48000.0, BODY_FEMALE, 2);
        v.set_source(&SourcePatch { f0: Some(220.), natural: Some(natural), ..Default::default() });
        v.schedule(&p.gestures);
        let mut at = [None; 3];
        while v.clock < o.t0 + 1.2 {
            v.render(&mut [0.0; 96]);
            let time = v.clock - o.t0 - 1.0;
            if time < -0.15 {
                continue;
            }
            let step = 12.0 * (v.glottis.f0_now / 220.0).log2() / 7.0;
            for (t, fraction) in at.iter_mut().zip([0.2, 0.5, 0.8]) {
                if step >= fraction {
                    t.get_or_insert(time);
                }
            }
        }
        let [a, mid, b] = at.map(Option::unwrap);
        (mid, b - a)
    };
    let (old_mid, old_width) = timings(0.0);
    let (mid, width) = timings(1.0);
    assert!(old_mid > 0.0 && (-0.045..0.0).contains(&mid), "{old_mid} -> {mid}");
    assert!((0.020..0.060).contains(&width) && old_width > width + 0.015, "{old_width} -> {width}");
}

#[test]
fn a_joined_pitch_builds_then_arrives_without_dragging() {
    // The previous gesture reached halfway in ~20 ms, then spent
    // 50–60 ms chasing the new note. Track the vibrating folds in
    // both directions and allow a little overshoot before settling.
    for step in [2.0, -2.0, 4.0, -4.0] {
        let o = SongOptions { support: 0.0, ..options() };
        let p = plan_song(&melody("ああ", &[57., 57. + step]), &o);
        let mut v = HumanVoice::new(48000., o.body.body(), 2);
        v.set_source(&SourcePatch { f0: Some(220.), natural: Some(1.), ..SourcePatch::NONE });
        v.schedule(&p.gestures);
        let mut track = Vec::new();
        while v.clock < o.t0 + 1.20 {
            v.render(&mut [0.; 96]);
            let t = v.clock - o.t0 - 1.;
            if t >= -0.20 {
                track.push((t, 12. * (v.glottis.f0_now / 220.).log2()));
            }
        }
        // Use each plateau as sung. A 20-cent drift already accounts for
        // the first tenth of a whole tone measured from equal temperament.
        let mean = |samples: &[(f64, f64)]| samples.iter().map(|s| s.1).sum::<f64>() / samples.len() as f64;
        let start = mean(&track[..30]);
        let end = mean(&track[track.len() - 30..]);
        assert!(((end - start) - step).abs() < 0.45);
        let mut at = [None; 3];
        let mut peak = 0.0_f64;
        for &(t, pitch) in &track[30..] {
            let change = (pitch - start) / (end - start);
            for (when, part) in at.iter_mut().zip([0.1, 0.5, 0.9]) {
                if change >= part {
                    when.get_or_insert(t);
                }
            }
            if t < 0.075 {
                peak = peak.max((change - 1.) * step.abs());
            }
        }
        let [a, mid, b] = at.map(Option::unwrap);
        let (early, late) = (mid - a, b - mid);
        println!("{step:+} semitones: {early:.3}/{late:.3} s, overshoot {peak:.2}");
        assert!((0.025..0.055).contains(&early) && (0.014..0.043).contains(&late));
        assert!((-0.04..0.0).contains(&mid) && peak < 0.65);
    }
}

#[test]
fn a_sung_swell_moves_the_actual_jaw_and_lips() {
    let o = options();
    let mut note = melody("え", &[62.0]);
    note[0].beats = 2.0;
    let p = plan_song(&note, &o);
    for natural in [0.0, 1.0] {
        let mut voice = HumanVoice::new(48000.0, BODY_FEMALE, 2);
        voice.set_source(&SourcePatch { natural: Some(natural), ..Default::default() });
        voice.schedule(&p.gestures);
        let [early, peak, late] = [0.30, 1.0, 1.75].map(|t| {
            while voice.clock < o.t0 + t {
                voice.render(&mut [0.0; 128]);
            }
            voice.artic.x
        });
        for (a, b, c) in [(early.jaw, peak.jaw, late.jaw), (early.lip_ap, peak.lip_ap, late.lip_ap)] {
            if natural == 0.0 {
                assert!((b - a).abs() < 0.0001 && (b - c).abs() < 0.0001, "{a} -> {b} -> {c}");
            } else {
                assert!(b > a + 0.005 && b > c + 0.005, "{a} -> {b} -> {c}");
                assert!(b - a < 0.1 && b - c < 0.1);
            }
        }
    }
}

#[test]
fn the_same_vowel_can_overlap_but_a_lip_closure_wins() {
    let at_peak = |natural, stop| {
        let mut v = HumanVoice::new(48000.0, BODY_FEMALE, 2);
        v.set_source(&SourcePatch { natural: Some(natural), ..Default::default() });
        v.schedule(&plan_song(&melody("えー", &[62., 62.]), &options()).gestures);
        if stop {
            let lips = Targets::default().with(ArticKey::LipAp, -0.3);
            v.schedule(&[Gesture::new(1.2, 1.45, 0.04, 0.04, 20.0, lips)]);
        }
        while v.clock < 1.348 {
            v.render(&mut [0.0; 64]);
        }
        v.artic.effective.lip_ap
    };
    assert!(at_peak(1., false) > at_peak(0., false) + 0.005);
    let sealed = at_peak(0., true);
    assert!(sealed < 0.0);
    assert_eq!(at_peak(1., true), sealed);
}

#[test]
fn only_adjacent_vowels_anticipate_the_next_shape() {
    let onset = |text: &str, natural| {
        let o = SongOptions { natural, ..options() };
        let p = plan_song(&melody(text, &[57., 57.]), &o);
        let gestures: Vec<_> = p.gestures.iter().filter(|g| g.targets.has(ArticKey::LipAp) && g.targets.has(ArticKey::TbX)).collect();
        assert_eq!(gestures.len(), 2);
        (gestures[0].t1, gestures[1].t0)
    };
    let (out, into) = onset("あい", 1.);
    let (a, b) = onset("あい", 0.);
    assert!((0.020..0.035).contains(&(a - out)) && (0.020..0.035).contains(&(b - into)));
    // (not か: it is a shorter consonant between vowels, so its vowel starts nearer the beat)
    assert_eq!(onset("あま", 1.), onset("あま", 0.));
}

#[test]
fn sung_pressure_moves_pitch_without_accumulating_an_error() {
    for natural in [0., 1.] {
        let mut v = HumanVoice::new(48000.0, BODY_FEMALE, 2);
        v.set_source(&SourcePatch { natural: Some(natural), f0: Some(300.), ..Default::default() });
        for (i, drive) in [0.65, 1.35, 0.65].into_iter().enumerate() {
            let at = 0.5 * i as f64;
            let targets = Targets::default().with(ControlKey::F0, 300.).with(ControlKey::BREATH, drive);
            v.schedule(&[Gesture::new(at, at + 0.5, 0.01, 0.01, 1.0, targets)]);
        }
        for (i, sign) in [-1., 1., -1.].into_iter().enumerate() {
            while v.clock < 0.45 + 0.5 * i as f64 {
                v.render(&mut [0.0; 96]);
            }
            let error = sign * (v.glottis.params.f0 - 300.0);
            if natural == 0. {
                assert!(error.abs() < 0.001, "{error} Hz");
            } else {
                assert!((1.0..5.41).contains(&error), "{error} Hz");
            }
        }
    }
}

#[test]
fn pressure_and_legato_match_across_render_block_boundaries() {
    let o = SongOptions { bpm: 120., ..options() };
    let p = plan_song(&melody("あおい", &[57., 62., 60.]), &o);
    for rate in [16000, 48000] {
        let render = |block| {
            let mut e = Engine::new(rate as f64);
            e.set_source(&SourcePatch { natural: Some(1.), ..Default::default() });
            e.schedule(&p.gestures, 0.03, true);
            let mut out = vec![0.0; rate * 2];
            for chunk in out.chunks_mut(block) {
                e.render(chunk);
            }
            assert!(out.iter().all(|v| v.is_finite()) && out.iter().any(|v| v.abs() > 0.01));
            out
        };
        assert!(render(37) == render(128), "different block sizes disagree at {rate} Hz");
    }
}

#[test]
fn the_steady_jet_develops_only_while_the_singers_folds_are_apart() {
    // Use the same gap through an unpitched breath and a sung /h/.
    // No extra hiss in an ordinary vowel, including the one after /h/. It was 2-3 times in /h/, which with さ し か
    // stood out of a song ("the consonants may be too strong": hill-climb log, "The consonants stick out").
    for natural in [0., 1.] {
        let mut v = HumanVoice::new(48000.0, BODY_FEMALE, 2);
        v.set_source(&SourcePatch { natural: Some(natural), ..Default::default() });
        let gap = Targets::default().with(ControlKey::ABDUCTION, 0.33);
        let pitch = Targets::default().with(ControlKey::F0, 300.);
        v.schedule(&[
            Gesture::new(0.0, 1.0, 0.02, 0.02, 1.0, Targets::default().with(ControlKey::BREATH, 1.0)),
            Gesture::new(0.0, 0.18, 0.02, 0.02, 5.0, gap),
            Gesture::new(0.25, 1.0, 0.02, 0.02, 6.0, pitch),
            Gesture::new(0.5, 0.70, 0.02, 0.02, 5.0, gap),
        ]);
        let [breath, before, during, after] = [0.14, 0.4, 0.62, 0.9].map(|t| {
            while v.clock < t {
                v.render(&mut [0.0; 128]);
            }
            v.airway.net.noise_sources()[0].gain
        });
        assert_eq!(breath, before);
        assert_eq!(before, after);
        if natural == 0.0 {
            assert_eq!(during, before);
        } else {
            assert!((1.2..1.8).contains(&(during / before)), "{}", during / before);
        }
    }
}
