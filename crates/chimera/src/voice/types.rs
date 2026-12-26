//! Voice types: people to start from. Each is a build (`BodyMix` with its `BodyTraits`), a way of
//! using the folds and a singing style; every value stays free to change afterwards. They are
//! musical starting points chosen by hand, not measurements of a singer or a class of singers.

use super::human_voice::SourcePatch;
use crate::anatomy::human::{BodyMix, BodyTraits};
use serde::Serialize;

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceType {
    pub id: &'static str,
    pub name: &'static str,
    pub body: BodyMix,
    /// one of `phonetics::sing::STYLES`
    pub style: &'static str,
    /// vibrato depth on held vowels (cents), before the style shapes it
    pub vibrato: f64,
    /// what it changes in the default source
    pub source: SourcePatch,
}

fn build(mix: BodyMix, size: f64, throat: f64, folds: f64, sinuses: f64) -> BodyMix {
    mix.with_traits(BodyTraits { size, throat, folds, sinuses, ..Default::default() })
}

/// A trained voice's own notes: wider than its build gives, so the register changes where it did (`BodyMix::range_shift`).
/// The usual parts' ranges in choral and opera writing, less a few notes at the ends. Design values.
fn sings(mix: BodyMix, low: f64, high: f64) -> BodyMix {
    mix.with_traits(BodyTraits { low, high, ..mix.traits })
}

/// The voice types, in the order the UI lists them.
pub fn voice_types() -> [VoiceType; 11] {
    const S: SourcePatch = SourcePatch::NONE;
    let (m, f, c) = (BodyMix::MALE, BodyMix::FEMALE, BodyMix::CHILD);
    [
        VoiceType { id: "soprano", name: "Soprano", body: sings(build(f, 0.96, 0.95, 0.92, 0.4), 56.0, 81.0), style: "opera", vibrato: 40.0, source: SourcePatch { tension: Some(0.6), brightness: Some(0.35), breathiness: Some(0.08), ..S } },
        VoiceType { id: "mezzo", name: "Mezzo", body: sings(build(f, 1.03, 1.05, 1.15, 0.4), 52.0, 77.0), style: "classical", vibrato: 38.0, source: SourcePatch { tension: Some(0.55), breathiness: Some(0.1), ..S } },
        VoiceType { id: "boysoprano", name: "Boy soprano", body: sings(build(c, 1.05, 1.0, 1.15, 0.3), 55.0, 79.0), style: "sacred", vibrato: 10.0, source: SourcePatch { tension: Some(0.5), brightness: Some(0.3), breathiness: Some(0.12), roughness: Some(0.05), ..S } },
        VoiceType { id: "countertenor", name: "Countertenor", body: sings(build(m, 0.96, 0.95, 0.95, 0.4), 53.0, 76.0), style: "classical", vibrato: 32.0, source: SourcePatch { tension: Some(0.6), brightness: Some(0.4), falsetto: Some(1.0), ..S } },
        VoiceType { id: "tenor", name: "Tenor", body: sings(build(m, 0.96, 0.94, 0.88, 0.4), 47.0, 70.0), style: "opera", vibrato: 38.0, source: SourcePatch { tension: Some(0.65), brightness: Some(0.45), breathiness: Some(0.08), ..S } },
        VoiceType { id: "baritone", name: "Baritone", body: sings(build(m, 1.02, 1.03, 1.08, 0.4), 43.0, 66.0), style: "solo", vibrato: 35.0, source: SourcePatch { tension: Some(0.6), brightness: Some(0.35), ..S } },
        VoiceType { id: "bass", name: "Bass", body: sings(build(m, 1.08, 1.14, 1.3, 0.5), 39.0, 62.0), style: "classical", vibrato: 30.0, source: SourcePatch { tension: Some(0.6), brightness: Some(0.35), cheeks: Some(0.2), ..S } },
        VoiceType { id: "enka", name: "Enka", body: sings(build(m, 0.98, 0.97, 0.95, 0.8), 45.0, 68.0), style: "enka", vibrato: 40.0, source: SourcePatch { tension: Some(0.68), brightness: Some(0.45), cheeks: Some(0.3), growl: Some(0.22), ..S } },
        VoiceType { id: "idol", name: "Idol", body: build(f, 0.9, 0.92, 0.88, 0.5), style: "anime", vibrato: 20.0, source: SourcePatch { tension: Some(0.5), brightness: Some(0.45), breathiness: Some(0.22), ..S } },
        VoiceType { id: "intimate", name: "Intimate", body: build(f, 1.0, 1.0, 1.05, 0.3), style: "pop", vibrato: 15.0, source: SourcePatch { pressure: Some(6.0), tension: Some(0.3), brightness: Some(0.2), breathiness: Some(0.55), cheeks: Some(0.3), ..S } },
        VoiceType { id: "rasp", name: "Rasp", body: build(m, 1.03, 1.0, 1.1, 0.3), style: "pop", vibrato: 25.0, source: SourcePatch { pressure: Some(10.0), tension: Some(0.68), brightness: Some(0.4), roughness: Some(0.3), growl: Some(0.5), ..S } },
    ]
}

pub fn voice_type(id: &str) -> Option<VoiceType> {
    voice_types().into_iter().find(|v| v.id == id)
}
