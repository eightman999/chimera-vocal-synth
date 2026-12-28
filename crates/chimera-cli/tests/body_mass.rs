//! Per-part mass edits on a single sustained vowel, with a moving microphone.
use serde_json::{Value, json};
use std::{fs, path::Path, process::{Command, Output}};

fn notes(dir: &Path, masses: Option<Value>, flags: &[&str]) -> Output {
    let mut score = json!({
        "bpm": 140, "lang": "es", "lyrics": "a", "notes": [[60, 1]], "preset": "solo",
        "source": {"tissue": 1, "natural": 1, "lungs": 1, "lungSupport": 0.85},
        "stage": {"mic": true, "mass": 1.1, "atlas": 0.25, "lean": 5},
        "micPath": [{"t": 0.5, "x": 0.25, "y": 0.45, "z": 0.1}]
    });
    if let Some(value) = masses {
        score["bodyMass"] = value;
    }
    fs::write(dir.join("score.json"), score.to_string()).unwrap();
    Command::new(env!("CARGO_BIN_EXE_chimera"))
        .current_dir(dir)
        .args(["render", "notes", "score.json", "take", "--float"])
        .args(flags)
        .output()
        .unwrap()
}

#[test]
fn mass_edits_follow_part_ids_and_survive_microphone_moves() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("mass-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let render = |masses, flags: &[&str]| {
        let result = notes(&dir, masses, &[flags, &["--motion", "body.csv"]].concat());
        assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
        (fs::read(dir.join("take.wav")).unwrap(), fs::read_to_string(dir.join("body.csv")).unwrap())
    };
    let base = render(None, &[]);
    assert!(base == render(Some(json!({})), &[]));
    assert!(base == render(Some(json!({"FJ3131": 1, "left_lung": 1})), &[]));

    // A rigid part (group -1) and two moving parts. The file lists them in reverse order.
    let changed = render(Some(json!({"FJ1252": 1.1, "FJ3131": 1.5, "left_lung": 0.5})), &[]);
    let file = r#"{"bodyMass":{"left_lung":0.5,"FJ3131":1.5,"FJ1252":1.1}}"#;
    fs::write(dir.join("parts.json"), file).unwrap();
    assert!(changed == render(None, &["--body-mass", "parts.json"]));
    assert!(base.0 != changed.0, "the new loads must reach the singer");
    let mut lines = base.1.lines();
    let keys: Vec<_> = lines.next().unwrap().split(',').collect();
    let initial: Vec<_> = lines.next().unwrap().split(',').collect();
    for (key, scale) in [("left_lung_mass_kg", 0.5), ("diaphragm_mass_kg", 1.5), ("right_lung_mass_kg", 1.0)] {
        let i = keys.iter().position(|k| *k == key).unwrap();
        let expected = initial[i].parse::<f64>().unwrap() * scale;
        assert!(expected > 0.);
        for row in changed.1.lines().skip(1) {
            let actual = row.split(',').nth(i).unwrap().parse::<f64>().unwrap();
            assert!((actual - expected).abs() < 1e-8, "{key}: {actual} vs {expected}");
        }
    }
    for name in ["parts.json", "score.json", "body.csv", "take.wav"] {
        fs::remove_file(dir.join(name)).unwrap();
    }
    fs::remove_dir(dir).unwrap();
}

#[test]
fn invalid_or_ambiguous_masses_never_overwrite_an_input() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("bad-mass-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let file = r#"{"bodyMass":{"left_lung":1}}"#;
    fs::write(dir.join("parts.json"), file).unwrap();
    fs::write(dir.join("take.wav"), file).unwrap();
    let reject = |masses, flags: &[&str], error: &str| {
        let result = notes(&dir, masses, flags);
        let message = String::from_utf8_lossy(&result.stderr);
        assert!(!result.status.success() && message.contains(error), "{flags:?}: {message}");
        for name in ["parts.json", "take.wav"] {
            assert!(fs::read(dir.join(name)).unwrap() == file.as_bytes());
        }
    };
    for value in [json!(null), json!([]), json!({"diaphragm":1}), json!({"left_lung":"1"}),
                  json!({"left_lung":0.499}), json!({"FJ3131":1.501})] {
        reject(Some(value), &[], "bodyMass");
    }
    let flag = ["--body-mass", "parts.json"];
    reject(Some(json!({})), &flag, "--body-mass");
    reject(None, &["--body-mass"], "--body-mass");
    reject(None, &[flag, flag].concat(), "--body-mass");
    reject(None, &["--body-mass", "take.wav"], "conflicts");
    reject(None, &[flag, ["--artic", "./take.wav"]].concat(), "conflicts");
    reject(None, &[flag, ["--artic", "trace"], ["--tele", "./trace"]].concat(), "conflicts");
    fs::write(dir.join("extra.json"), r#"{"bodyMass":{},"notes":[]}"#).unwrap();
    reject(None, &["--body-mass", "extra.json"], "expected only bodyMass");
    fs::remove_file(dir.join("extra.json")).unwrap();
    for output in ["--motion", "--artic", "--tele"] {
        reject(None, &[flag, [output, "./parts.json"]].concat(), "conflicts");
    }
    #[cfg(unix)]
    {
        fs::hard_link(dir.join("parts.json"), dir.join("alias.csv")).unwrap();
        reject(None, &[flag, ["--motion", "alias.csv"]].concat(), "conflicts");
        fs::remove_file(dir.join("alias.csv")).unwrap();
    }
    for name in ["parts.json", "take.wav", "score.json"] {
        fs::remove_file(dir.join(name)).unwrap();
    }
    fs::remove_dir(dir).unwrap();
}
