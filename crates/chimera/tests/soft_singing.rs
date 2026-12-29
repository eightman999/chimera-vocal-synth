//! Quiet attacks with the mechanical source. All motion starts from lung pressure.
use chimera::anatomy::human::BodyMix;
use chimera::phonetics::sing::{SongOptions, SungNote, plan_song, singer_preset};
use chimera::phonetics::japanese::word_syllables;
use chimera::phonetics::mandarin::pinyin_syllable;
use chimera::phonetics::{Plan, Segment, Syllable};
use chimera::voice::human_voice::{HumanVoice, SourcePatch, VoiceTelemetry, oversample_for};

fn vowel(ipa: &str, hz: f64, beats: f64) -> SungNote {
    let syl = Syllable { nucleus: Segment::new(ipa), ..Default::default() };
    SungNote { syl, midi: 69.0 + 12.0 * (hz / 440.0).log2(), beats }
}

fn sing(rate: f64, body: BodyMix, notes: &[SungNote]) -> (HumanVoice, Plan) {
    let p = singer_preset("solo");
    let o = SongOptions {
        body, t0: 0.3, bpm: 60., natural: 1., vibrato: 0., style: "solo".into(), meter: 4.,
        support: p.support, accent: p.accent, openness: p.openness, posture: Some(p.posture),
        register: p.register, pitch_adapt: p.pitch_adapt, lungs: p.lungs, ..Default::default()
    };
    let mut v = HumanVoice::new(rate, body.body(), oversample_for(rate));
    v.set_source(&SourcePatch {
        natural: Some(1.), tissue: Some(1.), pressure: Some(6.5), roughness: Some(0.),
        drift: Some(0.), lungs: Some(p.lungs), lung_support: Some(p.support),
        strain: Some(p.strain), raw: Some(p.raw), vibrato_pulse: Some(p.vibrato_pulse),
        ..SourcePatch::NONE
    });
    let plan = plan_song(notes, &o);
    v.schedule(&plan.gestures);
    (v, plan)
}

fn solo(rate: f64, body: BodyMix, notes: &[SungNote]) -> HumanVoice {
    sing(rate, body, notes).0
}

#[test]
fn quiet_support_arrives_before_the_vowel_swells_then_gives_way() {
    let mut v = solo(48000., BodyMix::MALE, &[vowel("i", 360., 1.5)]);
    let mut tele = VoiceTelemetry::default();
    let mut audio = [0.; 480];
    let closed = v.glottis.params.closed_gap;
    let mut first = 0;
    let mut pressure = [0.; 60];
    let mut narrowest = closed;
    for (i, lung) in pressure.iter_mut().enumerate() {
        v.render(&mut audio);
        v.telemetry(&mut tele);
        *lung = tele.p_lung;
        let cycles = v.glottis.tissue_state().cycles;
        if first == 0 && cycles > 0 {
            first = i + 1;
        }
        if cycles <= 8 {
            assert_eq!(v.glottis.params.closed_gap, closed);
        }
        narrowest = narrowest.min(v.glottis.params.closed_gap);
    }
    // The earlier blanket boost took too long to arrive, then added
    // a second push on top of the chest wall's pressure reserve.
    eprintln!("first {first}, pressure {:.3} -> {:.3}, closure {narrowest}", pressure[35], pressure[44]);
    assert!((31..=34).contains(&first));
    assert!(pressure[35] > 6.65 && pressure[44] < 7.08);
    assert!(narrowest > 0.0 && narrowest < 0.8 * closed);
    assert_eq!(v.source.pressure, 6.5);
    for _ in 0..24 {
        v.render(&mut audio);
    }
    assert_eq!(v.glottis.params.closed_gap, closed);
}

#[test]
fn keep_the_performers_breath_and_unassisted_closure() {
    for (pedal, patch) in [
        (1., SourcePatch::NONE),
        (0., SourcePatch { pressure: Some(9.), ..SourcePatch::NONE }),
        (0., SourcePatch { pressure: Some(4.), ..SourcePatch::NONE }),
        (0., SourcePatch { lung_support: Some(0.), ..SourcePatch::NONE }),
        (0., SourcePatch { tissue: Some(0.), ..SourcePatch::NONE }),
        (0., SourcePatch { natural: Some(0.), ..SourcePatch::NONE }),
        (0., SourcePatch { lungs: Some(0.), ..SourcePatch::NONE }),
    ] {
        let mut v = solo(16000., BodyMix::FEMALE, &[vowel("e", 530., 1.5)]);
        v.set_gate(pedal);
        v.set_source(&patch);
        let gap = v.glottis.params.closed_gap;
        for _ in 0..80 {
            v.render(&mut [0.; 160]);
            assert_eq!(v.glottis.params.closed_gap, gap);
        }
    }
}

#[test]
fn the_second_harmonic_survives_a_light_high_e() {
    use chimera::analysis::fft::{Fft, hann, power_spectrum_db};

    // The weak second harmonic is particularly audible on this vowel.
    // Measure the radiated signal well after pickup and allow for pitch drift.
    let rate = 44100.;
    let mut v = solo(rate, BodyMix::FEMALE, &[vowel("e", 530., 1.5)]);
    v.render(&mut vec![0.; 39690]);
    let start = v.glottis.tissue_state().cycles;
    let mut frame = vec![0.; 8820];
    v.render(&mut frame);
    let periods = v.glottis.tissue_state().cycles - start;
    assert!((101..=111).contains(&periods), "{periods} periods in 200 ms");
    let audio: Vec<_> = frame.iter().map(|&x| x as f64).collect();
    let db = power_spectrum_db(&audio, &Fft::new(16384), &hann(audio.len()));
    let peak = |hz: f64| {
        db.iter().enumerate()
            .filter(|(k, _)| (*k as f64 * rate / 16384. - hz).abs() < hz * 0.05)
            .map(|(_, &v)| v).fold(f64::NEG_INFINITY, f64::max)
    };
    let tilt = peak(530.) - peak(1060.);
    eprintln!("{periods} cycles, H1-H2 {tilt:.2} dB");
    assert!(tilt < 28., "H1-H2 {tilt:.2} dB");
    assert_eq!(v.source.upper_mass, 1.);
}

#[test]
fn upper_register_support_does_not_follow_the_render_buffer() {
    for rate in [16000, 48000, 96000] {
        let mut whole = solo(rate as f64, BodyMix::FEMALE, &[vowel("u", 660., 1.5)]);
        let mut split = whole.clone();
        let mut a = vec![0.; rate];
        let mut b = vec![0.; rate];
        whole.render(&mut a);
        for block in b.chunks_mut(97) {
            split.render(block);
        }
        assert!(a == b && a.iter().all(|s| s.is_finite()), "{rate} Hz");
        assert!(whole.glottis.tissue_state().cycles > 410, "{rate} Hz");
        assert!(a[rate * 3 / 4..].iter().any(|s| s.abs() > 0.001));
    }
}

fn kana(text: &str, hz: f64, beats: f64) -> SungNote {
    SungNote { syl: word_syllables(text).remove(0), ..vowel("", hz, beats) }
}

/// Completed lower-margin cycles in the second vowel, at quarter-millisecond resolution.
fn second_vowel(body: BodyMix, notes: [SungNote; 2]) -> (Vec<usize>, usize, usize) {
    let (mut v, plan) = sing(48000., body, &notes);
    let second = &plan.segments[1];
    let start = (second.t0 * 4000.).round() as usize + 120;
    let end = (second.t1 * 4000.).round() as usize - 20;
    let mut events = Vec::new();
    let mut prev = 0;
    for i in 1..=end {
        v.render(&mut [0.; 12]);
        let cycles = v.glottis.tissue_state().cycles;
        if cycles != prev && i > start {
            events.push(i);
        }
        prev = cycles;
    }
    (events, start, end)
}

#[test]
fn a_short_soft_leap_reaches_the_new_vowel_in_time() {
    let (events, _, end) = second_vowel(BodyMix::MALE, [kana("あ", 240., 0.250), kana("え", 445., 0.145)]);
    let tail = &events[events.partition_point(|&i| i <= end - 240)..];
    assert!(tail.len() > 20);
    let hz = 4000. * (tail.len() - 1) as f64 / (tail.last().unwrap() - tail[0]) as f64;
    let cents = 1200. * (hz / 445.).log2();
    eprintln!("last 60 ms {hz:.1} Hz, {cents:.1} cents");
    assert!(cents.abs() < 100.);
}

#[test]
fn the_high_weak_vowel_lasts_until_its_release() {
    let (mut events, start, end) = second_vowel(BodyMix::FEMALE, [kana("お", 295., 0.120), kana("い", 570., 0.350)]);
    events.insert(0, start);
    events.push(end);
    let longest = events.windows(2).map(|pair| pair[1] - pair[0]).max().unwrap();
    eprintln!("longest gap {} ms", longest as f64 / 4.);
    assert!(longest < 48, "lost 12 ms or more before the end of the vowel");
}

#[test]
fn the_folds_return_on_the_beat_after_a_quiet_aspirated_stop() {
    for (body, hz) in [(BodyMix::FEMALE, 595.), (BodyMix::MALE, 410.)] {
        // Mandarin ka keeps the longer aspiration specified by its front end.
        for name in ["か", "た", "ぱ", "ka"] {
            let note = if name == "ka" {
                SungNote { syl: pinyin_syllable(name, name).unwrap(), ..vowel("", hz, 0.22) }
            } else {
                kana(name, hz, 0.22)
            };
            let requested = note.syl.voice_lag.unwrap();
            let (mut v, plan) = sing(48000., body, &[note]);
            let air = plan.gestures.iter().find(|g| g.label_str() == "aspiration").unwrap();
            let mut first = None;
            for step in 1..=1520 {
                v.render(&mut [0.; 12]);
                if v.glottis.tissue_state().cycles > 0 {
                    first = Some(step as f64 / 4000.);
                    break;
                }
            }
            let onset = first.expect("lost the vowel");
            let lag = (onset - 0.3) * 1000.;
            eprintln!("{name} at {hz} Hz, first cycle {lag:+.2} ms from the beat");
            assert!(onset > air.t1, "voiced the held aspiration");
            let delay = onset - plan.segments.last().unwrap().t0;
            assert!((delay - requested).abs() < 0.010, "{name} expected {requested}, heard {delay}");
            assert!(lag.abs() < 10., "{name} at {hz} Hz, lag {lag} ms");
        }
    }
}
