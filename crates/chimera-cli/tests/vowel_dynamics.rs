//! Paired pressure contrasts on the same held /a/. No reference recordings.
use serde_json::{Value, json};
use std::{fs, process::Command};

#[test]
fn dynamics_change_vowel_travel_without_replacing_the_voice() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("opening-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let run = |score: &Value| {
        fs::write(dir.join("in.json"), score.to_string()).unwrap();
        Command::new(env!("CARGO_BIN_EXE_chimera")).current_dir(&dir)
            .args(["render", "notes", "in.json", "out", "--artic", "mouth.json"])
            .output().unwrap()
    };
    let note = json!({
        "bpm": 75, "lang": "es", "lyrics": "a", "notes": [[60, 1]], "voice": "mezzo",
        "preset": "solo", "vibrato": 0, "stage": {"recline": 90},
        "source": {"tissue": 1, "natural": 1, "lungs": 1, "lungSupport": 0.85, "pressure": 12}
    });
    for (key, bad) in [
        ("vowelDynamics", json!(-0.1)), ("vowelDynamics", json!(1.01)),
        ("vowelDynamics", json!(null)), ("vowelDynamics", json!("1")),
        ("vowelProfile", json!(2)), ("vowelProfile", json!("unknown")),
    ] {
        let mut invalid = note.clone();
        invalid[key] = bad;
        let r = run(&invalid);
        assert!(!r.status.success() && String::from_utf8_lossy(&r.stderr).contains(key));
        assert!(!dir.join("out.wav").exists());
    }
    let render = |score: &Value| {
        let out = run(score);
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let a: Value = serde_json::from_slice(&fs::read(dir.join("mouth.json")).unwrap()).unwrap();
        assert_eq!(a["body"], "female");
        assert_eq!(a["rate"], 100);
        let pos = ["lipAp", "jaw", "larynx"].map(|k| {
            let i = a["keys"].as_array().unwrap().iter().position(|key| key == k).unwrap();
            a["frames"][70][i].as_f64().unwrap()
        });
        (pos, fs::read(dir.join("out.wav")).unwrap())
    };
    let original = render(&note);
    let mut score = note.clone();
    score["vowelProfile"] = json!("mezzo");
    score["vowelDynamics"] = json!(0);
    assert_eq!(render(&score), original);
    score["vowelDynamics"] = json!(1);
    let full = render(&score);
    assert!(full.0[0] > original.0[0] && full.0[1] > original.0[1] && full.0[2] < original.0[2]);
    assert_ne!(full.1, original.1);
    score["source"]["pressure"] = json!(6.5);
    let soft = render(&score);
    score["vowelProfile"] = json!("tenor");
    let tenor = render(&score);
    assert!(soft.0[0] < tenor.0[0] && soft.0[1] < tenor.0[1] && soft.0[2] > tenor.0[2]);
    for f in ["in.json", "mouth.json", "out.wav"] {
        fs::remove_file(dir.join(f)).unwrap();
    }
    fs::remove_dir(dir).unwrap();
}
