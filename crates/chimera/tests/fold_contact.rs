//! A posture specifies how far apart the folds are, before scaling the person.
use chimera::anatomy::human::{BodyMix, BodyTraits};
use chimera::control::score::{ControlKey, Gesture, Targets};
use chimera::voice::human_voice::{HumanVoice, SourcePatch};

fn singer(body: BodyMix, softness: f64) -> HumanVoice {
    let mut v = HumanVoice::new(48000.0, body.body(), 2);
    v.set_source(&SourcePatch {
        f0: Some(220.0), natural: Some(1.0), pressure: Some(9.0), softness: Some(softness),
        ..SourcePatch::NONE
    });
    v.set_gate(1.0);
    v
}

#[test]
fn the_same_opening_devoices_small_and_large_singers() {
    for mix in [BodyMix::MALE, BodyMix::FEMALE, BodyMix::CHILD] {
        for size in [0.8, 1.0, 1.2] {
            let mut v = singer(mix.with_traits(BodyTraits { size, ..Default::default() }), 0.0);
            let spread = |a, b, gap| Gesture::new(a, b, 0.01, 0.01, 2.0, Targets::default().with(ControlKey::ABDUCTION, gap));
            // [s], [ɦ], [h], open vowel. The pressure and tongue never change.
            v.schedule(&[spread(0.01, 0.12, 0.3), spread(0.15, 0.26, 0.10), spread(0.29, 0.40, 0.33)]);
            let mut at = 0;
            for (end, voiced) in [(110, false), (250, true), (390, false), (500, true)] {
                v.render(&mut vec![0.0; 48 * (end - at)]);
                let gate = v.glottis.voicing;
                assert!(if voiced { gate > 0.75 } else { gate < 0.01 }, "{mix:?} scale {size} at {end} ms: {gate}");
                at = end;
            }
        }
    }
}

#[test]
fn maximum_softness_is_a_continuous_endpoint() {
    for body in [BodyMix::MALE, BodyMix::FEMALE] {
        let pulse = |soft| {
            let mut v = singer(body, soft);
            v.render(&mut [0.0; 9600]);
            (0..1200).map(|_| {
                v.render(&mut [0.0]);
                v.glottis.area
            }).collect::<Vec<_>>()
        };
        let delta = pulse(1.0).iter().zip(pulse(0.999999)).map(|(a,b)| (a-b).abs()).fold(0.0, f64::max);
        assert!(delta < 1e-5, "aperture jumped by {delta} cm² at full softness");
    }
}

#[test]
fn deeper_edges_meet_for_longer_at_the_same_pitch_and_length() {
    for mix in [BodyMix::MALE, BodyMix::FEMALE] {
        let fraction = |thickness| {
            let b = mix.with_traits(BodyTraits { thickness, ..Default::default() });
            assert_eq!(b.body().fold_length, mix.body().fold_length);
            let mut v = singer(b, 0.0);
            v.render(&mut [0.0; 9600]);
            let aperture = (0..9600).map(|_| {
                v.render(&mut [0.0]);
                v.glottis.area
            }).collect::<Vec<_>>();
            let lo = aperture.iter().copied().fold(f64::MAX, f64::min);
            let hi = aperture.iter().copied().fold(f64::MIN, f64::max);
            aperture.iter().filter(|&&a| a < lo + 0.05 * (hi - lo)).count() as f64 / aperture.len() as f64
        };
        let (thin, medium, thick) = (fraction(0.7), fraction(1.0), fraction(1.3));
        // The open phase saturates on very thin folds, so the two steps
        // need not be equal. Measure near-contact time through the whole sweep.
        assert!(thin < medium && medium < thick && thick - thin > 0.10, "{thin} {medium} {thick}");
    }
}

/// Compare average aperture relative to the peak in each cycle.
/// Independent adduction should colour a held note, without changing
/// the width of a steady pulse as much as a change of register.
#[test]
fn contact_moves_a_straight_tone_without_periodic_squeezing() {
    use chimera::physics::CM_H2O;
    use chimera::sources::glottis::ParametricGlottis;
    let mut g = ParametricGlottis::new(96_000.);
    g.params.f0 = 240.;
    g.params.natural = 1.;
    let mut widths = Vec::new();
    for cycle in 0..480 {
        let mut sum = 0.;
        let (mut lo, mut hi) = (f64::INFINITY, 0.0_f64);
        let mut n = 0;
        loop {
            let phase = g.cycle_phase();
            let area = g.next(8. * CM_H2O);
            lo = lo.min(area);
            hi = hi.max(area);
            sum += area;
            n += 1;
            assert!(n < 600);
            if g.cycle_phase() < phase {
                break;
            }
        }
        if cycle >= 48 {
            widths.push((sum / n as f64 - lo) / (hi - lo));
        }
    }
    widths.sort_by(f64::total_cmp);
    let span = widths[widths.len() * 19 / 20] - widths[widths.len() / 20];
    println!("pulse width, 5th–95th percentile {span:.3}");
    assert!((0.02..0.10).contains(&span));
}
