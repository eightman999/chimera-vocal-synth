//! A take changes a performance's random initial conditions, not the score or anatomy.
use chimera::airway::network::NoiseSpec;
use chimera::anatomy::human::{BODY_MALE, HumanBody};
use chimera::voice::human_voice::{HumanVoice, SourcePatch};

fn voice(take: u32) -> HumanVoice {
    HumanVoice::new(48000.0, HumanBody { take, ..BODY_MALE }, 2)
}

fn sing(take: u32, block: usize) -> Vec<f32> {
    let mut singer = voice(take);
    singer.set_source(&SourcePatch {
        f0: Some(220.0),
        natural: Some(1.0),
        vibrato_depth: Some(40.0),
        vibrato_pulse: Some(0.8),
        breathiness: Some(0.25),
        ..SourcePatch::NONE
    });
    singer.set_gate(1.0);
    let mut out = vec![0.0; 14400];
    for chunk in out.chunks_mut(block) {
        singer.render(chunk);
    }
    assert!(out.iter().all(|s| s.is_finite()) && out.iter().any(|s| s.abs() > 0.01));
    out
}

#[test]
fn a_take_replays_sample_for_sample_across_host_block_sizes() {
    let a = sing(99, 128);
    assert!(a == sing(99, 77));
    assert!(a != sing(0, 128));
    assert!(a != sing(98, 128));
}

#[test]
fn unison_does_not_lock_the_folds_or_the_vibrato() {
    let mut phases = std::collections::HashSet::new();
    let mut swings = std::collections::HashSet::new();
    for take in 0..100 {
        let mut folds = voice(take).glottis;
        let phase = folds.cycle_phase();
        if take == 0 {
            assert_eq!(phase, 0.0);
        }
        assert!(phases.insert(phase.to_bits()));
        folds.params.vibrato_pulse = 1.0;
        folds.params.vibrato_depth = 50.0;
        folds.next(8000.0);
        assert!(swings.insert(folds.vibrato_swing().to_bits()));
    }
}

#[test]
fn pitch_drift_changes_even_without_vibrato_or_jitter() {
    let drift = |take| {
        let mut folds = voice(take).glottis;
        folds.params.vibrato_depth = 0.0;
        folds.params.jitter = 0.0;
        folds.params.drift = 5.0;
        folds.next(8000.0);
        folds.f0_now
    };
    assert_eq!(drift(1), drift(1));
    assert_ne!(drift(1), drift(2));
    assert_ne!(drift(0), drift(1));
}

/// Feed both jets identical, steady flow so the only difference is their noise.
fn jets(take: u32) -> [f64; 2] {
    let mut airway = voice(take).airway;
    let g = airway.glottis_port;
    let net = &mut airway.net;
    net.set_noise_sources(&[NoiseSpec::new(g, 0, 0, 1e-6)]);
    net.set_voiced_turbulence(g, 1, 1, 1.0);
    net.u[g] = 500.0;
    net.branch_area[g] = 0.04;
    net.step();
    [net.psrc[0], net.psrc[1]]
}

#[test]
fn aspiration_and_voiced_turbulence_have_their_own_take() {
    let a = jets(1);
    let b = jets(2);
    assert_eq!(a, jets(1));
    for i in 0..2 {
        assert!(a[i].is_finite() && a[i] != 0.0);
        assert_ne!(a[i], b[i]);
    }
}

#[test]
fn the_rate_of_an_inaudible_vibrato_does_not_change_shimmer() {
    let mut a = voice(7).glottis;
    a.params.natural = 1.0;
    a.params.vibrato_depth = 0.0;
    a.params.vibrato_pulse = 0.55;
    a.params.vibrato_rate = 4.0;
    let mut b = a.clone();
    b.params.vibrato_rate = 8.0;
    for i in 0..48_000 {
        assert_eq!(a.next(8500.0), b.next(8500.0), "area at sample {i}");
    }
}

#[test]
fn a_sustained_vibrato_wanders_without_stumbling() {
    // Isolate the pulse from pitch drift, vowels and the score's
    // intentional quickening. One and a half seconds per take.
    let mut variation = vec![];
    for take in 0..21 {
        let mut folds = voice(take).glottis;
        folds.params.natural = 1.0;
        folds.params.vibrato_depth = 50.0;
        folds.params.vibrato_pulse = 0.55;
        folds.params.vibrato_rate = 5.76;
        let mut starts = vec![];
        for i in 0..192_000 {
            let prev = folds.vibrato_swing();
            folds.next(8500.0);
            if i >= 48_000 && prev <= 0.0 && folds.vibrato_swing() > 0.0 {
                starts.push(i as f64);
            }
        }
        assert!(starts.len() >= 6);
        let periods: Vec<_> = starts.windows(2).map(|w| w[1] - w[0]).collect();
        let n = periods.len() as f64;
        let mean = periods.iter().sum::<f64>() / n;
        let sd = (periods.iter().map(|p| (p - mean).powi(2)).sum::<f64>() / n).sqrt();
        variation.push(sd / mean);
    }
    variation.sort_by(f64::total_cmp);
    let median = variation[variation.len() / 2];
    println!("vibrato period variation, median of 21 takes {:.2}%", median * 100.0);
    assert!((0.025..0.07).contains(&median));
}
