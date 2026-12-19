//! Contract checks for `VoiceSource::natural`: sample-rate stability (16-96 kHz), block-size
//! independence, and zero denormals after release.
use chimera::anatomy::human::BodyName;
use chimera::engine::Engine;
use chimera::voice::human_voice::SourcePatch;

fn held_rms(fs: f64, body: BodyName) -> f64 {
    let mut e = Engine::new(fs);
    e.set_body(body);
    e.set_source(&SourcePatch { natural: Some(1.0), vibrato_depth: Some(35.0), ..Default::default() });
    e.set_gate(1.0);
    let mut out = vec![0.0f32; 2 * fs as usize];
    for chunk in out.chunks_mut(128) {
        e.render(chunk);
    }
    let tail = &out[fs as usize..];
    assert!(tail.iter().all(|x| x.is_finite()), "{body:?} at {fs} Hz, natural 1: NaN");
    (tail.iter().map(|&x| (x as f64) * (x as f64)).sum::<f64>() / tail.len() as f64).sqrt()
}

#[test]
fn natural_voice_holds_at_any_device_rate() {
    for (body, lo, hi) in [(BodyName::Male, 0.5, 2.0), (BodyName::Female, 0.5, 2.0), (BodyName::Child, 0.67, 1.5)] {
        let reference = held_rms(48000.0, body);
        for fs in [16000.0, 22050.0, 24000.0, 32000.0, 44100.0, 96000.0] {
            let rms = held_rms(fs, body);
            assert!(rms > lo * reference && rms < hi * reference, "{body:?} at {fs} Hz, natural 1: RMS {rms:.4}, 48 kHz {reference:.4}");
        }
    }
}

#[test]
fn natural_voice_is_independent_of_block_size() {
    let render = |block: usize| {
        let mut e = Engine::new(48000.0);
        e.set_source(&SourcePatch { natural: Some(1.0), vibrato_depth: Some(35.0), ..Default::default() });
        e.set_gate(1.0);
        let mut out = vec![0.0f32; 24000];
        for c in out.chunks_mut(block) {
            e.render(c);
        }
        out
    };
    assert_eq!(render(128), render(37));
}

#[test]
fn natural_voice_leaves_no_denormals_after_release() {
    let mut e = Engine::new(48000.0);
    e.set_source(&SourcePatch { natural: Some(1.0), vibrato_depth: Some(35.0), ..Default::default() });
    e.set_gate(1.0);
    let mut buf = [0.0f32; 128];
    for _ in 0..(48000 / 128) {
        e.render(&mut buf);
    }
    e.set_gate(0.0);
    for second in 1..=15 {
        for _ in 0..(48000 / 128) {
            e.render(&mut buf);
        }
        assert_eq!(e.denormal_states(), 0, "natural 1: denormal states {second} s after release");
    }
}
