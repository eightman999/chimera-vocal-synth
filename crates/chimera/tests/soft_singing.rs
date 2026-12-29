//! Quiet attacks with the mechanical source. All motion starts from lung pressure.
use chimera::anatomy::human::BodyMix;
use chimera::phonetics::sing::{SongOptions, SungNote, plan_song, singer_preset};
use chimera::phonetics::{Segment, Syllable};
use chimera::voice::human_voice::{HumanVoice, SourcePatch, VoiceTelemetry, oversample_for};

fn vowel(ipa: &str, hz: f64, beats: f64) -> SungNote {
    let syl = Syllable { nucleus: Segment::new(ipa), ..Default::default() };
    SungNote { syl, midi: 69.0 + 12.0 * (hz / 440.0).log2(), beats }
}

fn solo(rate: f64, body: BodyMix, notes: &[SungNote]) -> HumanVoice {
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
    v.schedule(&plan_song(notes, &o).gestures);
    v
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
