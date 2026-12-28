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
