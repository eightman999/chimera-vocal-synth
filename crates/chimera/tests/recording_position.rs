//! The receiver observes the actual mouth, nose and wall radiation.
//! Changing it must not alter pressures, articulation or the voice clock.
use chimera::anatomy::human::BodyMix;
use chimera::engine::Engine;
use chimera::voice::human_voice::SourcePatch;
use chimera::voice::stage::Stage;

fn singer(fs: f64, stage: Stage) -> Engine {
    let mut e = Engine::new(fs);
    e.set_stage(stage);
    e.set_source(&SourcePatch {
        pressure: Some(8.), tissue: Some(1.), natural: Some(1.), lungs: Some(1.),
        f0: Some(155.), ..SourcePatch::NONE
    });
    e.set_gate(1.);
    e
}

fn record(e: &mut Engine, n: usize, block: usize) -> [Vec<f32>; 2] {
    let mut l = vec![0.; n];
    let mut r = vec![0.; n];
    for (a, b) in l.chunks_mut(block).zip(r.chunks_mut(block)) {
        e.render_stereo(a, b);
    }
    [l, r]
}

fn power(samples: &[f32]) -> f64 {
    samples.iter().map(|&x| (x as f64).powi(2)).sum()
}

#[test]
fn real_radiation_has_mirror_symmetry_and_does_not_feed_the_microphone_back_into_the_folds() {
    for fs in [16000., 44100., 48000.] {
        let s = Stage { mic: true, mic_x: 0.4, mic_y: 0.3, mic_z: 0.1, ..Stage::default() };
        let mut main = singer(fs, s);
        let mut mirror = singer(fs, Stage { mic_x: -s.mic_x, ..s });
        let mut dry = singer(fs, Stage::default());
        let n = (fs * 0.30) as usize;
        let [l, r] = record(&mut main, n, 141);
        let [r2, l2] = record(&mut mirror, n, n);
        assert!(l == l2 && r == r2);
        assert!(power(&r) > 1.2 * power(&l) && power(&l) > 0.001);
        let [a, b] = record(&mut dry, n, 13);
        let mut mono = vec![0.; n];
        singer(fs, Stage::default()).render(&mut mono);
        assert!(a == b && a == mono);
        singer(fs, s).render(&mut mono);
        assert!(mono.iter().enumerate().all(|(i, &x)| x == 0.5 * (l[i] + r[i])));
        assert_eq!(main.voice().clock, dry.voice().clock);
        assert_eq!(main.voice().breath_motion(), dry.voice().breath_motion());
        assert_eq!(main.voice().airway.net.p, dry.voice().airway.net.p);
    }
}

#[test]
fn a_prepared_voice_starts_at_the_microphones_after_the_flight_time() {
    // Both capsules are over 4.1 m from all three radiators. Switching
    // from silence leaves no previous signal to crossfade into this gap.
    let stage = Stage { mic: true, mic_x: 3., mic_y: 3., mic_z: 2., ..Stage::default() };
    for fs in [16000., 44100., 48000.] {
        let mut e = Engine::new(fs);
        e.set_stage(stage);
        let mut next = Engine::prepare_voice(fs, BodyMix::FEMALE);
        e.install_voice(&mut next, BodyMix::FEMALE);
        e.set_gate(1.);
        let wait = (fs * 0.012) as usize;
        for channel in record(&mut e, (fs * 0.080) as usize, 71) {
            assert_eq!(power(&channel[..wait]), 0., "direct sound at {fs} Hz");
            assert!(power(&channel[wait..]) > 1e-6);
        }
    }
}

#[test]
fn moves_switches_and_body_replacements_work_across_arbitrary_audio_blocks() {
    let s = Stage { mic: true, mic_x: 0.7, ..Stage::default() };
    let mut a = singer(48000., s);
    let mut b = singer(48000., s);
    for i in 0..58 {
        let stage = Stage { mic_x: (i as f64 * 0.16 - 3.).min(3.), mic: !(19..32).contains(&i), ..s };
        for e in [&mut a, &mut b] {
            e.set_stage(stage);
            if i == 16 || i == 40 {
                e.set_body(if i == 16 { BodyMix::FEMALE } else { BodyMix::CHILD });
                assert_eq!(e.voice().stage(), stage);
            }
        }
        let stereo = record(&mut a, 701, 701);
        assert!(stereo == record(&mut b, 701, 59));
        assert!(stereo.iter().flatten().all(|x| x.is_finite() && x.abs() <= 1.0));
        if i == 29 {
            assert_eq!(stereo[0], stereo[1]);
        }
    }
}

#[test]
fn a_coincident_pair_is_mono_and_hostile_coordinates_stop_at_the_limits() {
    let s = Stage { mic: true, mic_x: f64::NAN, mic_y: f64::INFINITY,
        mic_z: 20., mic_width: -0.01, ..Stage::default() };
    assert!(s.validate().is_err());
    let mut e = singer(44100., s);
    assert_eq!(e.voice().stage(), Stage { mic: true, mic_z: 2., mic_width: 0., ..Stage::default() });
    let [l, r] = record(&mut e, 10800, 113);
    assert!(l == r && power(&l) > 1e-4);
}
