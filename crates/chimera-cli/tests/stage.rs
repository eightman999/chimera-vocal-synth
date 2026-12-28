//! Render one held vowel with a saved voice, changing only the recording position.
use serde_json::{Value, json};
use std::{fs, process::Command};

fn check_wav(b: &[u8], channels: u16, bits: u16) -> usize {
    let word = |i| u16::from_le_bytes([b[i], b[i + 1]]);
    let dword = |i| u32::from_le_bytes(b[i..i + 4].try_into().unwrap());
    let stride = channels * (bits / 8);
    assert_eq!(&b[..4], b"RIFF");
    assert_eq!(dword(4) as usize, b.len() - 8);
    assert_eq!(&b[8..16], b"WAVEfmt ");
    assert_eq!(word(20), if bits == 32 { 3 } else { 1 });
    assert_eq!((word(22), dword(24)), (channels, 48000));
    assert_eq!(dword(28), 48000 * u32::from(stride));
    assert_eq!((word(32), word(34)), (stride, bits));
    assert_eq!(&b[36..40], b"data");
    assert_eq!(dword(40) as usize, b.len() - 44);
    assert_eq!(dword(40) % u32::from(stride), 0);
    (b.len() - 44) / stride as usize
}

#[test]
fn notes_stage_preserves_dry_pcm_and_places_the_mic_in_both_wav_formats() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("notes-stage-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let command = |stage: Option<Value>, flags: &[&str]| {
        let mut score = json!({"bpm": 140, "lyrics": "あ", "notes": [[60, 1]]});
        if let Some(stage) = stage {
            score["stage"] = stage;
        }
        fs::write(dir.join("score.json"), score.to_string()).unwrap();
        Command::new(env!("CARGO_BIN_EXE_chimera"))
            .current_dir(&dir)
            .args([
                "render",
                "notes",
                "score.json",
                "take",
                "--voice-file",
                concat!(env!("CARGO_MANIFEST_DIR"), "/tests/voice-settings.json"),
            ])
            .args(flags)
            .output()
            .unwrap()
    };
    let render = |stage, flags: &[&str]| {
        let result = command(stage, flags);
        assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
        let audio = fs::read(dir.join("take.wav")).unwrap();
        fs::remove_file(dir.join("take.wav")).unwrap();
        audio
    };
    let dry = render(None, &[]);
    let n = check_wav(&dry, 1, 16);
    assert!(dry == render(Some(json!({"mic": false, "micX": 0.4})), &[]));

    let stage = Some(json!({"mic": true, "micX": 0.35, "micY": 0.42, "micZ": 0.04, "micWidth": 0.2}));
    let stereo = render(stage.clone(), &[]);
    assert_eq!(check_wav(&stereo, 2, 16), n);
    let tracked = render(stage.clone(), &["--artic", "posture.json", "--tele", "take.tele"]);
    assert!(tracked == stereo, "tracking changed the stereo render");
    let tracks: Value = serde_json::from_slice(&fs::read(dir.join("posture.json")).unwrap()).unwrap();
    assert_eq!(tracks["frames"].as_array().unwrap().len(), 1 + n.div_ceil(480));
    let tele = fs::read(dir.join("take.tele")).unwrap();
    assert_eq!(&tele[..4], b"CHTL");
    assert_eq!(u32::from_le_bytes(tele[16..20].try_into().unwrap()) as usize, 1 + n / 768);

    let float = render(stage, &["--float"]);
    assert_eq!(check_wav(&float, 2, 32), n);
    let mut energy = [0.0; 2];
    for (i, (bytes, pcm)) in float[44..].chunks_exact(4).zip(stereo[44..].chunks_exact(2)).enumerate() {
        let x = f32::from_le_bytes(bytes.try_into().unwrap()) as f64;
        assert!(x.is_finite());
        assert_eq!(chimera::math::js_round(x.clamp(-1.0, 1.0) * 32767.0) as i16, i16::from_le_bytes(pcm.try_into().unwrap()));
        energy[i % 2] += x * x;
    }
    assert!(energy[1] > energy[0] && energy[0] > 0.0, "expected a nearer right capsule, got {energy:?}");

    for invalid in [json!([]), json!({"mic": 1}), json!({"micx": 0.5}), json!({"micWidth": 0.41}), json!({"neck": 31})] {
        let result = command(Some(invalid), &[]);
        assert!(!result.status.success() && String::from_utf8_lossy(&result.stderr).contains("stage"));
        assert!(!dir.join("take.wav").exists());
    }
    for name in ["score.json", "posture.json", "take.tele"] {
        fs::remove_file(dir.join(name)).unwrap();
    }
    fs::remove_dir(dir).unwrap();
}

#[test]
fn motion_observes_the_render_without_changing_audio_or_other_tracks() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("notes-motion-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let command = |flags: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_chimera"))
            .current_dir(&dir)
            .args(["render", "notes", "input.json", "take"])
            .args(flags)
            .output()
            .unwrap()
    };
    let read = |name| fs::read(dir.join(name)).unwrap();
    let render = |flags: &[&str]| {
        let result = command(flags);
        assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
        read("take.wav")
    };
    let tracks = ["--artic", "face.json", "--tele", "head.tele"];
    let motion = ["--motion", "motion.csv"];
    for mic in [false, true] {
        let score = json!({
            "bpm": 152, "lyrics": "あ", "notes": [[60, 1]], "natural": 1, "lungs": 1, "source": { "tissue": 1 },
            "stage":{"mic":mic, "micX":0.25, "lean":8, "recline":15, "toes":0.75},
        });
        fs::write(dir.join("input.json"), score.to_string()).unwrap();
        let format = if mic { &["--float"][..] } else { &[][..] };
        let baseline = render(format);
        let n = check_wav(&baseline, if mic { 2 } else { 1 }, if mic { 32 } else { 16 });
        assert!(baseline == render(&[format, &motion].concat()));
        let csv = fs::read_to_string(dir.join("motion.csv")).unwrap();
        fs::remove_file(dir.join("motion.csv")).unwrap();
        assert!(baseline == render(&[format, &tracks].concat()));
        let (face, tele) = (read("face.json"), read("head.tele"));
        assert!(baseline == render(&[format, &tracks, &motion].concat()));
        assert!(face == read("face.json") && tele == read("head.tele"));
        assert!(csv.as_bytes() == read("motion.csv"));

        let mut lines = csv.lines();
        let keys = lines.next().unwrap().split(',').collect::<Vec<_>>();
        assert_eq!(keys.len(), 18 + 42 * 3);
        assert_eq!(keys.iter().collect::<std::collections::HashSet<_>>().len(), keys.len());
        assert_eq!(&keys[..2], ["frame", "time_s"]);
        assert_eq!(keys[8], "pressure_delta_cmH2O");
        assert_eq!(keys[12], "feet_total_n");
        for names in keys[18..].chunks_exact(3) {
            let prefix = names[0].strip_suffix("_displacement_m").unwrap();
            assert_eq!(names[1], format!("{prefix}_velocity_m_s"));
            assert_eq!(names[2], format!("{prefix}_mass_kg"));
        }
        let heart = keys.iter().position(|x| *x == "heart_displacement_m").unwrap();
        let mut rows = 0;
        let mut moved = false;
        for (i, line) in lines.enumerate() {
            let row = line.split(',').map(|x| x.parse::<f64>().unwrap()).collect::<Vec<_>>();
            assert!(row.len() == keys.len() && row.iter().all(|x| x.is_finite()));
            assert_eq!(row[0], (i * 960) as f64);
            assert_eq!(row[1], i as f64 / 50.);
            assert!(row[10] > 0. && row[11] > 0. && row[12] > 0.);
            assert!((row[12] - row[13..=15].iter().sum::<f64>()).abs() < 1e-8);
            assert!((row[10].powi(2) - row[11].powi(2) - row[12].powi(2)).abs() < 1e-6);
            assert!((0.0..=1.0).contains(&row[17]));
            assert!(row[18..].chunks_exact(3).all(|load| load[2] >= 0.));
            assert!(row[heart + 2] > 0.);
            moved |= row[heart].abs() > 0. && row[heart + 1].abs() > 0. && row[3] != 0.;
            rows += 1;
        }
        assert_eq!(rows, 1 + n / 960);
        assert!(moved, "the CSV must contain the moving body");
    }

    let previous = read("take.wav");
    for flags in [
        &["--motion"][..],
        &["--motion", "--tele", "head.tele"],
        &["--motion", "a.csv", "--motion", "b.csv"],
        &["--motion", "./take.wav"],
        &["--motion", "input.json"],
        &["--motion", "./face.json", "--artic", "face.json"],
        &["--motion", "head.tele", "--tele", "./head.tele"],
    ] {
        let result = command(flags);
        assert!(!result.status.success() && String::from_utf8_lossy(&result.stderr).contains("--motion"));
        assert!(previous == read("take.wav"));
    }
    for name in ["input.json", "take.wav", "face.json", "head.tele", "motion.csv"] {
        fs::remove_file(dir.join(name)).unwrap();
    }
    fs::remove_dir(dir).unwrap();
}

#[test]
fn mic_path_follows_file_time_and_preserves_the_recording_clocks() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("notes-mic-path-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let run = |score: &Value, flags: &[&str]| {
        fs::write(dir.join("score.json"), score.to_string()).unwrap();
        Command::new(env!("CARGO_BIN_EXE_chimera"))
            .current_dir(&dir)
            .args(["render", "notes", "score.json", "take"])
            .args(flags)
            .output()
            .unwrap()
    };
    let render = |score: &Value, flags: &[&str]| {
        let result = run(score, flags);
        assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
        let wav = fs::read(dir.join("take.wav")).unwrap();
        fs::remove_file(dir.join("take.wav")).unwrap();
        check_wav(&wav, 2, 16);
        wav
    };
    let mut score = json!({
        "bpm": 100, "t0": 0.30, "lyrics": "あ", "notes": [[60, 1]],
        "natural":1, "lungs":1, "source":{"tissue":1},
        "stage":{"mic":true,"micX":0.35,"micY":0.45,"micZ":0.04,"micWidth":0.24,"lean":6,"neck":9}
    });
    let fixed = render(&score, &[]);
    let point = |t: f64, x: f64| json!({"t":t, "x":x, "y":0.45, "z":0.04});
    score["micPath"] = json!([point(0., 0.35), point(0.437, 0.35), point(0.982, 0.35)]);
    assert!(render(&score, &[]) == fixed, "a stationary trajectory changed the WAV");

    // An implicit starting point holds the stage coordinates until the first
    // equal key, then the microphone crosses the midline of the singing face.
    score["micPath"] = json!([point(0.48, 0.35), point(0.62, -0.35)]);
    let moving = render(&score, &[]);
    assert!(moving[..44 + 48000 * 48 / 100 * 4] == fixed[..44 + 48000 * 48 / 100 * 4]);
    let energy = |lo: usize, hi: usize| {
        let mut power = [0f64; 2];
        for (i, c) in moving[44 + lo * 4..44 + hi * 4].chunks_exact(2).enumerate() {
            let sample = i16::from_le_bytes(c.try_into().unwrap()) as f64;
            power[i % 2] += sample * sample;
        }
        power
    };
    let [l0, r0] = energy(48000 * 36 / 100, 48000 * 44 / 100);
    let [l1, r1] = energy(48000 * 71 / 100, 48000 * 82 / 100);
    assert!(r0 > l0 && l1 > r1 && l0 > 0. && r1 > 0., "expected a right-to-left crossing");
    let flags = ["--artic", "face.json", "--tele", "voice.tele", "--motion", "motion.csv"];
    assert!(moving == render(&score, &flags));

    // An explicit key at t=0 overrides a different stage location before
    // propagation starts. Reflecting that path swaps the two capsules.
    score["stage"]["micX"] = json!(-1.);
    score["micPath"] = json!([point(0., 0.35), point(0.48, 0.35), point(0.62, -0.35)]);
    assert!(moving == render(&score, &[]));
    score["micPath"] = json!([point(0., -0.35), point(0.48, -0.35), point(0.62, 0.35)]);
    let mirror = render(&score, &[]);
    assert!(moving[44..].chunks_exact(4).zip(mirror[44..].chunks_exact(4)).all(|(a, b)| a[..2] == b[2..] && a[2..] == b[..2]));

    for invalid in [
        json!(null),
        json!([]),
        json!({}),
        json!([[0, 0, 0, 0]]),
        json!([{"t":0,"x":0,"y":0}]),
        json!([{"t":0,"x":0,"y":0,"z":0,"width":0}]),
        json!([{"t":0,"x":"NaN","y":0,"z":0}]),
        json!([point(-0.1, 0.)]),
        json!([point(0.4, 0.), point(0.4, 0.)]),
        json!([point(0.4, 0.), point(0.3, 0.)]),
        json!([point(0., 3.01)]),
        json!([{"t":0,"x":0,"y":-3.01,"z":0}]),
        json!([{"t":0,"x":0,"y":0,"z":2.01}]),
    ] {
        score["micPath"] = invalid;
        let result = run(&score, &[]);
        assert!(!result.status.success() && String::from_utf8_lossy(&result.stderr).contains("micPath"));
        assert!(!dir.join("take.wav").exists());
    }
    score["stage"]["mic"] = json!(false);
    score["micPath"] = json!([point(0., 0.)]);
    let result = run(&score, &[]);
    assert!(!result.status.success() && String::from_utf8_lossy(&result.stderr).contains("stage.mic"));
    for name in ["score.json", "face.json", "voice.tele", "motion.csv"] {
        fs::remove_file(dir.join(name)).unwrap();
    }
    fs::remove_dir(dir).unwrap();
}
