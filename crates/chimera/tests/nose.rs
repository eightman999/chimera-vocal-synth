//! The nose must not sound blocked: a hum (the mouth shut, the velum down) rings low and strong.
//! With one maxillary sinus and soft, lossy nasal walls /m n/ were 7-8 dB short of a real singer's
//! at 150-350 Hz, their lowest resonance 200 Hz wide or more (hill-climb log, "a blocked nose").
use chimera::airway::frequency::{find_peaks, transfer_function};
use chimera::anatomy::human::{ArticKey, BodyName, NEUTRAL, rest_tip};
use chimera::phonetics::planner::vowel_artic;
use chimera::voice::human_airway::HumanAirway;

/// The lowest resonance (Hz), its width 3 dB down (Hz) and its level (dB) of the airway from the glottis.
fn lowest(body: BodyName, set: &[(ArticKey, f64)]) -> (f64, f64, f64) {
    let base = vowel_artic("ə", if body == BodyName::Male { "male" } else { "female" }.into()).unwrap();
    let mut a = base.apply_to(&NEUTRAL);
    let tip = rest_tip(a.jaw, a.tb_x, a.tb_y);
    (a.tt_x, a.tt_y) = (tip.x, tip.y);
    for (k, x) in set {
        *a.get_mut(*k) = *x;
    }
    let mut air = HumanAirway::new(96000.0, body.body());
    air.apply(&a, 0.0);
    let freqs: Vec<f64> = (0..900).map(|i| 50.0 + 2.0 * i as f64).collect();
    let db = transfer_function(&air.net.linear_elements(), air.pharynx.first_node(), &freqs, &[air.glottis_port]).pressure_db;
    let mag: Vec<f64> = db.iter().map(|d| chimera::math::pow(10.0, d / 20.0)).collect();
    let peak = find_peaks(&freqs, &mag, 150.0)[0].freq;
    let i = ((peak - 50.0) / 2.0).round() as usize;
    let down = |j: &usize| db[*j] < db[i] - 3.0;
    let (lo, hi) = ((0..i).rev().find(down).unwrap_or(0), (i..db.len()).find(down).unwrap());
    (peak, freqs[hi] - freqs[lo], db[i])
}

#[test]
fn a_hum_is_not_blocked() {
    for (body, f_max) in [(BodyName::Male, 345.0), (BodyName::Female, 380.0)] {
        for (name, shut) in [("m", &[(ArticKey::LipAp, -0.3)][..]), ("n", &[(ArticKey::TtX, 6.85), (ArticKey::TtY, 9.4)][..])] {
            let set: Vec<_> = shut.iter().copied().chain([(ArticKey::Velum, 0.45)]).collect();
            let (f, bw, db) = lowest(body, &set);
            println!("{body:?} /{name}/ {f:.0} Hz, {bw:.0} wide, {db:.1} dB");
            assert!(f < f_max && bw < 150.0, "{body:?} /{name}/: lowest resonance {f:.0} Hz, {bw:.0} wide, {db:.1} dB");
        }
    }
}
