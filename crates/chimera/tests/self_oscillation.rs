//! The mechanical source in the complete instrument, with the pressure
//! across the glottal port supplied by the airway, not a laboratory load.
use chimera::anatomy::human::BodyMix;
use chimera::engine::Engine;
use chimera::phonetics::planner::vowel_artic;
use chimera::voice::human_voice::{DEFAULT_SOURCE, SourcePatch, VoiceSource, VoiceTelemetry, oversample_for};

fn singer(rate: usize, body: BodyMix, f0: f64) -> Engine {
    let mut e = Engine::new(rate as f64);
    e.set_body(body);
    e.set_artic(&vowel_artic("a", body).unwrap(), None);
    e.set_source(&SourcePatch {
        f0: Some(f0),
        natural: Some(1.0),
        tissue: Some(1.0),
        pressure: Some(9.0),
        ..SourcePatch::NONE
    });
    e.set_gate(1.0);
    e
}

#[test]
fn air_pressure_and_device_rate_do_not_detune_a_sustained_vowel() {
    // At 22 cm water the old tension limit left 110 Hz at 124 Hz.
    for rate in [8000, 16000, 32000, 44100, 48000, 96000, 192000] {
        for (body, hz) in [(BodyMix::MALE, 110.0), (BodyMix::FEMALE, 220.0), (BodyMix::CHILD, 330.0)] {
            let mut e = singer(rate, body, hz);
            let mut samples = vec![0.0; rate / 2];
            for (i, pressure) in [9.0, 22.0, 6.0].into_iter().enumerate() {
                e.set_source(&SourcePatch { pressure: Some(pressure), ..SourcePatch::NONE });
                e.render(&mut samples);
                assert!(samples.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
                assert!(samples[rate * 2 / 5..].iter().any(|s| s.abs() > 0.001));
                let x = e.voice().glottis.tissue_state();
                assert_eq!(x.steps as usize, (i + 1) * samples.len() * oversample_for(rate as f64));
                assert!((x.hz / hz - 1.0).abs() < 0.035, "{rate} Hz, pressure {pressure}: {} Hz instead of {hz}", x.hz);
                assert!(x.voicing > 0.99);
                let mut t = VoiceTelemetry::default();
                e.telemetry(&mut t);
                assert_eq!(t.f0, e.voice().glottis.tissue_state().hz);
            }
        }
    }
}

#[test]
fn maximum_breathiness_leaks_air_without_detuning_the_vibrating_edge() {
    // Damping the entire opening, including the posterior leak, dropped
    // the 220 and 330 Hz voices by more than two semitones.
    for (body, hz) in [(BodyMix::FEMALE, 220.0), (BodyMix::CHILD, 330.0)] {
        let mut e = singer(48000, body, hz);
        let mut sound = vec![0.0; 48 * 480];
        e.render(&mut sound);
        e.set_source(&SourcePatch { breathiness: Some(1.0), ..SourcePatch::NONE });
        e.render(&mut sound);
        let t = e.voice().glottis.tissue_state();
        assert!(t.voicing > 0.95 && (t.hz / hz - 1.0).abs() < 0.03, "{t:?}");
        // Check the pressure that left the lips too. The pitch request
        // and an internal counter alone cannot establish audible voicing.
        let lag = (48000.0 / hz).round() as usize;
        let held = &sound[48 * 200..];
        let dot = |d: usize| held.iter().zip(&held[d..]).map(|(&a, &b)| f64::from(a) * f64::from(b)).sum::<f64>();
        let power = dot(0);
        assert!(power > 1e-4 && dot(lag) / power > 0.7, "peak at the requested period was lost at {hz} Hz");
    }
}

#[test]
fn a_different_load_changes_motion_at_the_same_pitch_command() {
    let mut open = singer(48000, BodyMix::MALE, 165.0);
    open.render(&mut [0.0; 15000]);
    let mut rounded = open.voice().clone();
    rounded.set_articulation(&vowel_artic("u", BodyMix::MALE).unwrap(), None);
    for _ in 0..100 {
        open.voice_mut().render(&mut [0.0; 128]);
        rounded.render(&mut [0.0; 128]);
    }
    let a = &open.voice().glottis;
    let b = &rounded.glottis;
    assert_eq!(a.params.f0, b.params.f0);
    let (x, y) = (a.tissue_state(), b.tissue_state());
    assert!(x.cycles > 60 && y.cycles > 60);
    assert!((x.lower - y.lower).abs() + (x.upper - y.upper).abs() > 1e-4);
}

#[test]
fn toggling_and_streaming_the_same_controls_are_block_independent() {
    fn play(block: usize, stream: bool) -> Vec<f32> {
        let mut e = singer(48000, BodyMix::FEMALE, 270.0);
        let mut out = Vec::new();
        let mut steps = 0;
        for (mode, len) in [(0.0, 2613), (1.0, 16801), (0.0, 9005), (1.0, 12212)] {
            let patch = SourcePatch {
                tissue: Some(mode),
                pressure: Some(9.0),
                upper_mass: Some(0.92),
                fold_coupling: Some(1.07),
                fold_asymmetry: Some(0.06),
                ..SourcePatch::NONE
            };
            e.set_source(&patch);
            let mut buf = vec![0f32; len];
            for piece in buf.chunks_mut(block) {
                if stream {
                    e.set_source(&patch);
                }
                e.render(piece);
            }
            let state = e.voice().glottis.tissue_state();
            if mode == 1.0 {
                steps += 2 * len;
                assert!(state.hz > 250.0 && state.hz < 290.0);
            }
            assert_eq!(state.steps as usize, steps);
            out.extend(buf);
        }
        out
    }
    let reference = play(128, false);
    for block in [1, 37, 2048] {
        let b = play(block, true);
        assert!(reference.iter().zip(&b).all(|(a, b)| a.to_bits() == b.to_bits()), "block {block}");
    }
}

#[test]
fn each_material_dial_changes_the_folds_only_when_enabled() {
    let render = |tissue, edit: SourcePatch| {
        let mut e = singer(48000, BodyMix::FEMALE, 262.0);
        e.set_source(&SourcePatch { tissue: Some(tissue), ..edit });
        let mut samples = vec![0.0; 15000];
        e.render(&mut samples);
        assert!(samples.iter().all(|v| v.is_finite()));
        (samples, e.voice().glottis.tissue_state().upper_velocity)
    };
    let (reference, _) = render(0.0, SourcePatch::NONE);
    let (mechanical, vel) = render(1.0, SourcePatch::NONE);
    for edit in [
        SourcePatch { upper_mass: Some(1.14), ..SourcePatch::NONE },
        SourcePatch { fold_coupling: Some(0.9), ..SourcePatch::NONE },
        SourcePatch { fold_damping: Some(1.08), ..SourcePatch::NONE },
        SourcePatch { rest_gap: Some(0.83), ..SourcePatch::NONE },
        SourcePatch { fold_asymmetry: Some(0.08), ..SourcePatch::NONE },
    ] {
        assert!(render(0.0, edit).0 == reference);
        let (changed, v) = render(1.0, edit);
        assert!((vel - v).abs() > 1e-6);
        assert!(mechanical[9600..].iter().zip(&changed[9600..]).any(|(a, b)| (a - b).abs() > 0.001));
    }
}

#[test]
fn saved_sources_before_the_switch_and_new_patches_round_trip() {
    let mut legacy = serde_json::to_value(DEFAULT_SOURCE).unwrap();
    for key in ["tissue", "upperMass", "foldCoupling", "foldDamping", "restGap", "foldAsymmetry", "abdomen"] {
        legacy.as_object_mut().unwrap().remove(key).unwrap();
    }
    let restored: VoiceSource = serde_json::from_value(legacy).unwrap();
    assert_eq!(restored, DEFAULT_SOURCE);
    let full = VoiceSource {
        tissue: 1.0,
        upper_mass: 0.82,
        fold_coupling: 1.17,
        fold_damping: 0.84,
        rest_gap: 1.25,
        fold_asymmetry: 0.07,
        abdomen: 0.47,
        ..restored
    };
    let mut patch = SourcePatch::NONE;
    patch.merge(&SourcePatch::from_source(&full));
    let mut result = DEFAULT_SOURCE;
    patch.apply(&mut result);
    assert_eq!(result, full);
}

#[test]
fn releasing_the_breath_leaves_no_fictitious_frequency_or_subnormal_motion() {
    let mut e = singer(16000, BodyMix::FEMALE, 330.0);
    e.render(&mut [0.0; 8192]);
    assert!(e.voice().glottis.tissue_state().cycles > 100);
    e.set_gate(0.0);
    for _ in 0..160 {
        e.render(&mut [0.0; 1024]);
        assert_eq!(e.denormal_states(), 0);
    }
    let t = e.voice().glottis.tissue_state();
    assert_eq!((t.hz, t.voicing, t.lower, t.upper), (0.0, 0.0, 0.0, 0.0));
}

#[test]
fn the_smallest_tract_radiates_the_commanded_high_note_under_pressure() {
    use chimera::analysis::fft::{Fft, hann, power_spectrum_db};

    // With the first formant close to the note the fold cycle count stayed
    // on target, but the radiated /a/ peaked at 1160 Hz instead of 1100 Hz.
    let mut body = BodyMix::CHILD;
    let t = &mut body.traits;
    t.size = 0.8;
    t.throat = 0.8;
    t.folds = 0.6;
    t.thickness = 0.7;
    t.tube = 0.85;
    t.fossa = 0.8;
    let mut e = singer(48000, body, 550.0);
    e.set_gate(0.0);
    let mut samples = vec![0.0; 48 * 480];
    e.render(&mut samples[..48 * 60]);
    e.set_gate(1.0);
    e.render(&mut samples);
    e.set_source(&SourcePatch {
        f0: Some(1100.0),
        pressure: Some(22.0),
        tension: Some(1.0),
        breathiness: Some(0.0),
        ..SourcePatch::NONE
    });
    e.render(&mut samples);
    let frame: Vec<_> = samples[48 * 280..].iter().map(|&x| x as f64).collect();
    let fft = Fft::new(frame.len().next_power_of_two());
    let spectrum = power_spectrum_db(&frame, &fft, &hann(frame.len()));
    let peak = (0..spectrum.len()).max_by(|&a, &b| spectrum[a].total_cmp(&spectrum[b])).unwrap();
    let hz = peak as f64 * 48000.0 / fft.n as f64;
    assert!((hz - 1100.0).abs() <= 20.0, "radiated /a/ peaked at {hz:.1} Hz");
}

#[test]
fn the_childs_soft_sung_u_starts_on_the_beat() {
    use chimera::phonetics::sing::{SongOptions, SungNote, midi_to_hz, plan_song, singer_preset};
    use chimera::phonetics::{Segment, Syllable};
    use chimera::voice::human_voice::HumanVoice;

    let solo = singer_preset("solo");
    let options = SongOptions {
        body: BodyMix::CHILD,
        bpm: 60.0,
        t0: 0.3,
        style: "solo".into(),
        meter: 4.0,
        natural: 1.0,
        support: solo.support,
        openness: solo.openness,
        accent: solo.accent,
        posture: Some(solo.posture),
        register: solo.register,
        pitch_adapt: solo.pitch_adapt,
        catch_breath: solo.catch_breath,
        lungs: solo.lungs,
        vibrato_shape: solo.vibrato_shape,
        ..Default::default()
    };
    let syl = Syllable { text: "u".into(), nucleus: Segment::new("u"), word_end: true, ..Default::default() };
    let note = SungNote { midi: 67.0, beats: 1.4, syl };
    let mut voice = HumanVoice::new(48000.0, options.body.body(), 2);
    voice.set_source(&SourcePatch {
        tissue: Some(1.0),
        f0: Some(midi_to_hz(note.midi)),
        pressure: Some(6.0),
        tension: Some(0.55),
        natural: Some(1.0),
        lungs: Some(solo.lungs),
        lung_support: Some(solo.support),
        vibrato_pulse: Some(solo.vibrato_pulse),
        strain: Some(solo.strain),
        raw: Some(solo.raw),
        ..SourcePatch::NONE
    });
    voice.output_gain *= 0.125;
    voice.schedule(&plan_song(&[note], &options).gestures);
    let mut samples = vec![0.0; 48 * 1360];
    voice.render(&mut samples);

    // Three consecutive 20 ms frames within 20 dB of the sustained vowel.
    // Use frame centres, 5 ms apart. The weak onset used to take 200 ms.
    let power =
        |ms: usize| samples[(ms - 10) * 48..(ms + 10) * 48].iter().map(|&x| (x as f64).powi(2)).sum::<f64>() / 960.0;
    let mut steady: Vec<_> = (650..1350).step_by(5).map(power).collect();
    steady.sort_by(f64::total_cmp);
    let plateau = steady[steady.len() / 2];
    assert!(plateau > 1e-8, "inaudible sustained /u/");
    let threshold = (plateau * 0.01).max(1e-8);
    let onset = (0..500).step_by(5).find(|&delay| (0..3).all(|i| power(300 + delay + i * 5) > threshold));
    assert!(matches!(onset, Some(0..=100)), "child /u/ onset delay in ms: {onset:?}");
}

#[test]
fn a_breathy_singer_can_start_a_rounded_vowel_without_waiting_for_a_swell() {
    use chimera::phonetics::english::EnglishG2P;
    use chimera::phonetics::sing::{SongOptions, SungNote, midi_to_hz, plan_song, singer_preset};
    use chimera::phonetics::syllables::lyrics_to_syllables;
    use chimera::voice::types::voice_type;

    // Same early 200 ms as the browser's vowel probe. Making all of
    // the static opening membranous left "う" a whisper for 460 ms.
    let voice = voice_type("intimate").unwrap();
    let mut body = voice.body;
    body.traits.take = 1.0;
    let style = singer_preset(voice.style);
    let options = SongOptions {
        body,
        bpm: 60.0,
        t0: 0.06,
        style: voice.style.into(),
        natural: style.natural,
        support: style.support,
        openness: style.openness,
        posture: Some(style.posture),
        register: style.register,
        pitch_adapt: style.pitch_adapt,
        lungs: style.lungs,
        ..Default::default()
    };
    let syl = lyrics_to_syllables("う", &EnglishG2P::new()).remove(0);
    // At ±12% tension a high, airy "う" also started, then lost the
    // oscillation for 170 ms as the folds relaxed after the attack.
    // With the compliant chest at the same effort a second take
    // exposed an interruption around 320–420 ms at 330–415 Hz.
    for (midi, difference, take) in [
        (57.0, 0.0, 1.0), (63.0, 0.0, 1.0), (68.0, 0.0, 1.0),
        (63.0, 0.12, 1.0), (65.0, 0.12, 1.0), (68.0, 0.12, 1.0),
        (64.0, 0.12, 0.0), (66.0, 0.12, 0.0), (68.0, 0.12, 0.0),
    ] {
        body.traits.take = take;
        let options = SongOptions { body, ..options.clone() };
        let mut e = Engine::new(48000.0);
        e.set_body(body);
        let hz = midi_to_hz(midi);
        e.set_source(&SourcePatch {
            f0: Some(hz),
            tissue: Some(1.0),
            fold_asymmetry: Some(difference),
            natural: Some(style.natural),
            lungs: Some(style.lungs),
            lung_support: Some(style.support),
            raw: Some(style.raw),
            strain: Some(style.strain),
            ..voice.source
        });
        let plan = plan_song(&[SungNote { midi, beats: 1.5, syl: syl.clone() }], &options);
        e.schedule(&plan.gestures, 0.0, false);
        e.render(&mut [0.0; 12_000]);
        for i in 0..10 {
            let mut samples = [0.0; 960];
            let count = e.voice().glottis.tissue_state().cycles;
            e.render(&mut samples);
            let cycles = e.voice().glottis.tissue_state().cycles - count;
            assert!((f64::from(cycles) - 0.020 * hz).abs() <= 1.5, "{hz} Hz, frame {i}: {cycles} cycles");
            assert!(samples.iter().map(|x| x * x).sum::<f32>() > 960.0 * 1e-8);
        }
    }
}

#[test]
fn an_unpowered_closure_can_move_the_edges_but_cannot_sing() {
    use chimera::control::score::{ControlKey, Gesture, Targets};
    for count in [1, 12] {
        let mut e = Engine::new(48000.0);
        e.set_source(&SourcePatch { tissue: Some(1.0), ..SourcePatch::NONE });
        let gestures = (0..count)
            .map(|i| {
                let t = 0.04 + i as f64 * 0.04;
                Gesture::new(t, t + 0.012, 0.006, 0.006, 8.0, Targets::default().with(ControlKey::CLOSURE, 1.0))
            })
            .collect::<Vec<_>>();
        e.schedule(&gestures, 0.0, false);
        let mut moved = false;
        for _ in 0..360 {
            let mut block = [0f32; 96];
            e.render(&mut block);
            let g = &e.voice().glottis;
            moved |= g.tissue_state().lower.abs() > 0.001;
            assert!(block.iter().all(|&x| x == 0.0));
            assert_eq!(g.tissue_state().cycles, 0);
            assert_eq!(g.f0_now, 0.0);
            assert_eq!(g.voicing, 0.0);
        }
        assert!(moved);
    }
}

#[test]
fn silent_material_controls_do_not_change_the_prescribed_source_under_a_partial_gate() {
    fn play(edit: bool) -> Vec<f32> {
        let mut e = Engine::new(48000.0);
        e.set_source(&SourcePatch { pressure: Some(11.0), natural: Some(1.0), f0: Some(210.0), ..SourcePatch::NONE });
        e.set_gate(0.53);
        let mut data = vec![0.0; 24000];
        for (i, w) in data.chunks_mut(97).enumerate() {
            if edit && i >= 140 {
                let x = if i % 2 == 0 { 1.1 } else { 1.0 };
                e.set_source(&SourcePatch { upper_mass: Some(x), fold_asymmetry: Some(x - 1.0), ..SourcePatch::NONE });
            }
            e.render(w);
        }
        data
    }
    let a = play(false);
    let b = play(true);
    assert!(a.iter().any(|x| x.abs() > 0.001));
    assert_eq!(a.iter().zip(b).position(|(&x, y)| x != y), None);
}

#[test]
fn changing_left_right_tension_does_not_restart_the_note() {
    for rate in [16000, 48000] {
        let mut e = singer(rate, BodyMix::MALE, 165.0);
        let mut piece = vec![0.0; rate / 100];
        for _ in 0..30 {
            e.render(&mut piece);
        }
        for target in [0.12, 0.04, 0.0] {
            let start = *e.voice().glottis.tissue_state();
            e.set_source(&SourcePatch { fold_asymmetry: Some(target), ..SourcePatch::NONE });
            let edit = *e.voice().glottis.tissue_state();
            assert_eq!((edit.lower, edit.asymmetry, edit.cycles), (start.lower, start.asymmetry, start.cycles));
            let mut split: f64 = 0.0;
            for _ in 0..25 {
                e.render(&mut piece);
                let s = e.voice().glottis.tissue_state();
                assert!(piece.iter().all(|x| x.is_finite() && x.abs() <= 1.0));
                assert!(s.voicing > 0.95 && (120.0..210.0).contains(&s.hz), "{rate} Hz: {s:?}");
                split = split.max(s.lower_offset.abs());
            }
            let s = e.voice().glottis.tissue_state();
            assert!((s.asymmetry - target).abs() < 1e-10);
            assert!(s.cycles > start.cycles + 35 && (s.hz / 165.0 - 1.0).abs() < 0.04);
            if target == 0.0 {
                assert_eq!((s.asymmetry, s.lower_offset, s.upper_offset), (0.0, 0.0, 0.0));
                assert_eq!((s.lower_velocity_offset, s.upper_velocity_offset), (0.0, 0.0));
            } else {
                assert!(split > 0.0001);
            }
        }
    }
}
