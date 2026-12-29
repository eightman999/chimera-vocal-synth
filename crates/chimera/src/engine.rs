//! The instrument: one human voice (any body), the creatures, and the beatbox sequencer, driven by
//! commands. This is what the browser's AudioWorklet runs and what a DAW wraps as a source module.
//!
//! Contract (see docs/rust-engine.md):
//! - Commands take effect at once, between `render` calls. A host that needs sample accuracy
//!   splits its block at the event.
//! - `render` advances in 128-sample sub-blocks on an absolute sample count. The sequencer ticks at
//!   each sub-block boundary, so the output does not depend on the host's block size.
//! - Rendering, gestures, releases, artic/source/gate changes and beat edits allocate nothing once
//!   warm. A body or creature switch builds a new airway network (it allocates).

use crate::anatomy::human::{ArticPatch, BodyMix, BodyName};
use crate::control::beat_player::BeatPlayer;
use crate::control::score::{Gesture, GestureScore};
use crate::creatures::types::CreatureDef;
use crate::creatures::voice::{CreatureTelemetry, CreatureVoice};
use crate::phonetics::beatbox::{BeatStep, MAX_SOUND_GESTURES};
use crate::voice::stage::Stage;
use crate::voice::human_voice::{HumanVoice, SourcePatch, VoiceTelemetry, oversample_for};

/// Samples per sub-block: the browser's render quantum, kept for every host.
pub const SUB_BLOCK: usize = 128;
/// Gestures taken from one schedule command (as the TypeScript worklet did).
/// Also the wasm record area's size: the worklet sends a longer plan in pieces of this many.
pub const MAX_SCHEDULE: usize = 4000;

/// Default pitch per body (Hz): the presets', blended geometrically in between, over the folds' own
/// length (a string twice as long sounds an octave lower at the same stress; Titze 1989).
pub fn default_f0(body: impl Into<BodyMix>) -> f64 {
    let body = body.into();
    let f = |b: BodyName| match b {
        BodyName::Male => 110.0,
        BodyName::Female => 205.0,
        BodyName::Child => 260.0,
    };
    let f0 = match body.preset() {
        Some(b) => f(b),
        None => crate::math::exp(body.blend(|b| crate::math::ln(f(b)))),
    };
    f0 / body.traits.folds
}

/// Identity of the voice the engine is playing (the browser's "ready" message).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VoiceInfo {
    pub body: BodyMix,
    pub n_ph: usize,
    pub n_or: usize,
}

pub struct Engine {
    pub sample_rate: f64,
    body: BodyMix,
    voice: HumanVoice,
    /// the performer's breath (the voice's own gate also follows the score)
    gate_level: f64,
    /// samples rendered so far (sub-block phase)
    pos: u64,
    /// Last delivered sample and the short ramp across a body change.
    last: [f32; 2],
    from: [f32; 2],
    ramp_len: usize,
    ramp_left: usize,
    /// One beatbox hit. Scheduled gestures go straight into the score.
    scratch: Vec<Gesture>,
    beat: BeatPlayer,
    /// a creature playing instead of the human voice (whose clock then stands still)
    creature: Option<CreatureVoice>,
}

impl Engine {
    pub fn new(sample_rate: f64) -> Engine {
        crate::init();
        let body = BodyMix::MALE;
        Engine { sample_rate, body, voice: Self::make_voice(sample_rate, body, GestureScore::new()), gate_level: 0.0, pos: 0, last: [0.0; 2], from: [0.0; 2], ramp_len: 0, ramp_left: 0, scratch: Vec::with_capacity(MAX_SOUND_GESTURES), beat: BeatPlayer::new(), creature: None }
    }

    fn make_voice(fs: f64, body: BodyMix, score: GestureScore) -> HumanVoice {
        let mut v = HumanVoice::with_score(fs, body.body(), oversample_for(fs), score);
        v.set_source(&SourcePatch::f0(default_f0(body)));
        v
    }

    pub fn info(&self) -> VoiceInfo {
        VoiceInfo { body: self.body, n_ph: self.voice.airway.n_ph, n_or: self.voice.airway.n_or }
    }

    pub fn voice(&self) -> &HumanVoice {
        &self.voice
    }

    pub fn voice_mut(&mut self) -> &mut HumanVoice {
        &mut self.voice
    }

    /// Switch the human body. The performer's settings carry over: source (pitch reset to the
    /// new body's default), posture, breath. Allocates (a new airway network).
    pub fn set_body(&mut self, body: impl Into<BodyMix>) -> VoiceInfo {
        let body: BodyMix = body.into();
        // A synchronous switch discards the old voice. Reuse its large
        // score allocation here only. Prepared voices own separate scores.
        let mut next = Self::make_voice(self.sample_rate, body.clamped(), self.voice.score.take_storage());
        self.install_voice(&mut next, body)
    }

    /// A voice ready for [`Engine::install_voice`] on an audio thread. Allocates, so build it
    /// elsewhere. It has rendered a moment of silence, because a voice's first control step sizes
    /// some of its buffers.
    pub fn prepare_voice(sample_rate: f64, body: impl Into<BodyMix>) -> Box<HumanVoice> {
        let body: BodyMix = body.into();
        let mut voice = Box::new(Self::make_voice(sample_rate, body.clamped(), GestureScore::new()));
        voice.render(&mut [0.0; SUB_BLOCK]);
        voice
    }

    /// Switch to a voice built for this `body` and sample rate, as [`Engine::set_body`] does.
    /// Allocates and frees nothing: `voice` holds the old voice afterwards, for the caller to free
    /// where it may.
    pub fn install_voice(&mut self, voice: &mut HumanVoice, body: impl Into<BodyMix>) -> VoiceInfo {
        let body: BodyMix = body.into();
        let body = body.clamped();
        if self.creature.is_none() {
            self.begin_switch();
        }
        core::mem::swap(&mut self.voice, voice);
        let prev = voice;
        self.body = body;
        let mut src = SourcePatch::from_source(&prev.source);
        src.f0 = Some(default_f0(body));
        self.voice.set_source(&src);
        self.voice.copy_body_masses(prev);
        self.voice.vowel_dynamics = prev.vowel_dynamics;
        // A prepared voice has rendered silence to size its buffers. Its
        // clock is nonzero, but it has no live signal to fade into the mic.
        self.voice.configure_stage(prev.stage(), true);
        let mut target = ArticPatch::default();
        for (k, x) in prev.artic.target.to_array().iter().enumerate() {
            target.values[k] = Some(*x);
        }
        self.voice.set_articulation(&target, Some(prev.artic.tip_free));
        // the performer's breath, not the voice's (which includes breath from the score)
        self.voice.set_gate(self.gate_level);
        self.voice.bend = prev.bend;
        self.voice.bend_sm = prev.bend_sm;
        self.voice.score_glide = prev.score_glide;
        self.voice.bend_glide = prev.bend_glide;
        // the new voice's clock starts at zero: keep the beat's phase across the switch, and
        // queue again the hits the old voice's score was holding (built for the new body)
        self.beat.body = body;
        self.beat.rebase(self.voice.clock - prev.clock);
        self.beat.rewind(self.voice.clock);
        self.info()
    }

    pub fn set_artic(&mut self, values: &ArticPatch, tip_free: Option<bool>) {
        self.voice.set_articulation(values, tip_free);
    }

    pub fn set_stage(&mut self, stage: Stage) {
        self.voice.set_stage(stage);
    }

    pub fn set_source(&mut self, values: &SourcePatch) {
        self.voice.set_source(values);
    }

    /// Bend the voice's pitch by this ratio (1: none), on top of whatever it is singing.
    pub fn set_bend(&mut self, ratio: f64) {
        self.voice.bend = ratio;
    }

    /// Pitch glide time constant while a score controls pitch (s), floored at 30 ms.
    pub fn set_score_glide(&mut self, seconds: f64) {
        self.voice.score_glide = seconds;
    }

    /// Optional pitch-bend glide time constant override (s); `None` uses 30 ms while scored and
    /// `source.glide` otherwise.
    pub fn set_bend_glide(&mut self, seconds: Option<f64>) {
        self.voice.bend_glide = seconds;
    }

    pub fn set_gate(&mut self, level: f64) {
        self.gate_level = level;
        self.voice.set_gate(level);
        if let Some(c) = self.creature.as_mut() {
            c.set_gate(level);
        }
    }

    // ---------------------------------------------------------------- creatures

    /// Play a creature instead of the human voice (`None`: back to the human), starting from
    /// these settings (param index, value). Returns its definition. Allocates (a new airway).
    pub fn set_creature(&mut self, def: Option<&'static CreatureDef>, initial: &[(usize, f64)]) -> Option<&'static CreatureDef> {
        if self.creature.is_some() || def.is_some() {
            self.begin_switch();
        }
        self.creature = def.map(|d| {
            let mut c = CreatureVoice::new(d, self.sample_rate, initial);
            c.set_gate(self.gate_level);
            c
        });
        def
    }

    pub fn creature(&self) -> Option<&CreatureVoice> {
        self.creature.as_ref()
    }

    /// The performer's settings for the creature (param index, value).
    pub fn set_creature_params(&mut self, values: &[(usize, f64)]) {
        if let Some(c) = self.creature.as_mut() {
            c.set_params(values);
        }
    }

    /// Play a call of the creature (its index in the def); `pitch` scales its pitch params.
    pub fn play_call(&mut self, call: usize, pitch: Option<f64>, amp: Option<f64>) {
        if let Some(c) = self.creature.as_mut() {
            c.play_call(call, pitch, amp.unwrap_or(1.0));
        }
    }

    pub fn stop_call(&mut self) {
        if let Some(c) = self.creature.as_mut() {
            c.stop_call();
        }
    }

    /// The creature's telemetry (see [`CreatureVoice::telemetry`]); false when the human plays.
    pub fn creature_telemetry(&mut self, out: &mut CreatureTelemetry) -> bool {
        match self.creature.as_mut() {
            Some(c) => {
                c.telemetry(out);
                true
            }
            None => false,
        }
    }

    /// Schedule gestures planned with times relative to "now": they are shifted onto the voice
    /// clock by `clock + lead`. Returns that offset (the plan's time 0 on the voice clock). One
    /// call takes `MAX_SCHEDULE` gestures at most, and no more than the score has room for; the
    /// rest is counted as dropped.
    pub fn schedule(&mut self, gestures: &[Gesture], lead: f64, replace: bool) -> f64 {
        self.schedule_iter(gestures.iter().copied(), lead, replace)
    }

    /// As [`Self::schedule`], decoding only the prefix that will fit. The
    /// worklet can feed the score directly from its fixed record area.
    pub fn schedule_iter(&mut self, gestures: impl ExactSizeIterator<Item = Gesture>, lead: f64, replace: bool) -> f64 {
        let off = self.voice.clock + lead;
        if replace {
            self.voice.cancel_score();
        }
        // the plugin calls this from its audio callback, for a note's Speak line and for a pad, so
        // one call stays a schedule's worth (a score's worth a call, four notes on one sample, took
        // it past a 32-sample buffer). The rest is counted at once, unshifted
        let len = gestures.len();
        let n = len.min(MAX_SCHEDULE).min(self.voice.score.room());
        for mut g in gestures.take(n) {
            g.t0 += off;
            g.t1 += off;
            self.voice.schedule_one(g);
        }
        self.voice.score.refuse(len - n);
        off
    }

    /// Count `n` gestures of a plan as dropped, unseen: the rest of one sent in pieces (through
    /// the wasm record area) once the score had no room.
    pub fn refuse(&mut self, n: usize) {
        self.voice.score.refuse(n);
    }

    /// The vibrato depth (cents) of sung notes already scheduled, the sounding one included.
    pub fn set_sung_vibrato(&mut self, cents: f64) {
        self.voice.score.set_vibrato(cents);
    }

    pub fn stop_speech(&mut self) {
        self.voice.cancel_score();
    }

    /// End the open-ended gestures with this tag now (a sung note released).
    pub fn release(&mut self, tag: f64) {
        self.voice.release(tag);
    }

    pub fn score(&self) -> &GestureScore {
        &self.voice.score
    }

    /// How many of the human voice's decaying states are denormal numbers (for tests: none should
    /// be; see `AirwayNetwork::flush_tiny`).
    pub fn denormal_states(&self) -> usize {
        self.voice.denormal_states()
    }

    /// The voice clock (s): the time base of scheduled gestures.
    pub fn clock(&self) -> f64 {
        self.voice.clock
    }

    // A fresh airway may start silent; a suspended voice may resume at
    // full pressure. Bridge either boundary from the last output without
    // rendering a second voice on the audio thread.
    fn begin_switch(&mut self) {
        self.from = self.last;
        // Capture both counts together. The rate for the next voice can
        // change between render calls while this transition is still active.
        self.ramp_len = (self.sample_rate * 0.003) as usize;
        self.ramp_left = self.ramp_len;
    }

    /// Render `out.len()` samples.
    pub fn render(&mut self, out: &mut [f32]) {
        self.render_channels(out, None);
    }

    /// Render one scene into two synchronous channels without advancing the clock twice.
    pub fn render_stereo(&mut self, left: &mut [f32], right: &mut [f32]) {
        assert_eq!(left.len(), right.len());
        self.render_channels(left, Some(right));
    }

    fn render_channels(&mut self, out: &mut [f32], mut right: Option<&mut [f32]>) {
        let mut i = 0;
        while i < out.len() {
            let phase = (self.pos % SUB_BLOCK as u64) as usize;
            if phase == 0 {
                self.sub_block_start();
            }
            let n = (SUB_BLOCK - phase).min(out.len() - i);
            let left = &mut out[i..i + n];
            let other = right.as_mut().map(|r| &mut r[i..i + n]);
            match (self.creature.as_mut(), other) {
                (Some(c), r) => {
                    c.render(left);
                    if let Some(dest) = r {
                        dest.copy_from_slice(left);
                    }
                }
                (None, Some(r)) => self.voice.render_stereo(left, r),
                (None, None) => self.voice.render(left),
            }
            i += n;
            self.pos += n as u64;
        }
        if self.ramp_left > 0 {
            let len = self.ramp_len as f32;
            for (i, y) in out.iter_mut().take(self.ramp_left).enumerate() {
                let t = self.ramp_left as f32 / len;
                let w = t * t * (3.0 - 2.0 * t);
                if let Some(r) = &mut right {
                    r[i] = w * self.from[1] + (1.0 - w) * r[i];
                    *y = w * self.from[0] + (1.0 - w) * *y;
                } else {
                    *y = w * (0.5 * (self.from[0] + self.from[1])) + (1.0 - w) * *y;
                }
                self.ramp_left -= 1;
            }
        }
        if let Some(&y) = out.last() {
            self.last = [y, right.and_then(|r| r.last().copied()).unwrap_or(y)];
        }
    }

    /// Per-sub-block bookkeeping: the sequencer schedules the hits within its horizon.
    fn sub_block_start(&mut self) {
        if self.creature.is_some() {
            return; // the human voice (and its sequencer) waits while a creature plays
        }
        let voice = &mut self.voice;
        let clock = voice.clock;
        self.beat.tick(clock, &mut |gs| voice.schedule(gs));
    }

    // ---------------------------------------------------------------- beatbox sequencer

    /// Replace the pattern (at most 128 steps; `None` is a rest).
    pub fn set_beat_steps(&mut self, steps: &[Option<BeatStep>]) {
        self.beat.set_steps(steps);
    }

    /// Change tempo/swing (`None`: keep). The next unscheduled step keeps its time.
    pub fn set_beat_tempo(&mut self, bpm: Option<f64>, swing: Option<f64>) {
        let b = &mut self.beat;
        b.set_tempo(bpm.unwrap_or(b.bpm), swing.unwrap_or(b.swing));
    }

    /// Start or stop the sequencer. Stopping also silences hits already scheduled.
    pub fn set_beat_playing(&mut self, playing: bool) {
        if playing && !self.beat.playing {
            self.beat.start(self.voice.clock);
        }
        if !playing && self.beat.playing {
            self.beat.stop();
            // hits already scheduled within the horizon would still sound
            self.voice.cancel_score();
        }
    }

    pub fn beat(&self) -> &BeatPlayer {
        &self.beat
    }

    /// Run the sequencer from a host's transport for this block: see [`BeatPlayer::follow`].
    pub fn beat_follow(&mut self, beats: f64, beats_end: f64, bpm: f64, delay: f64) {
        let voice = &mut self.voice;
        let clock = voice.clock;
        self.beat.follow(clock, beats, beats_end, bpm, delay, &mut |gs| voice.schedule(gs));
    }

    /// Stop following the host. Hits already scheduled would still sound, so they go too.
    pub fn beat_stop_following(&mut self) {
        if self.beat.following() {
            self.beat.stop_following();
            self.voice.cancel_score();
        }
    }

    /// Set-up time this sound needs before its hit (s). No allocation.
    pub fn beat_lead(&mut self, id: &str) -> f64 {
        BeatPlayer::lead_in_with(id, self.body, &mut self.scratch)
    }

    /// Play one sound with its acoustic hit at `hit` on the voice clock, lasting `len` unless it's
    /// released earlier by `tag`. No allocation.
    pub fn beat_hit_at(&mut self, step: &BeatStep, hit: f64, len: f64, tag: Option<f64>) {
        self.scratch.clear();
        self.beat.gestures(step, hit, len, &mut self.scratch);
        if tag.is_some() {
            for g in self.scratch.iter_mut() {
                g.tag = tag;
            }
        }
        self.voice.schedule(&self.scratch);
    }

    /// End the gestures with this tag at this time on the voice clock.
    pub fn release_at(&mut self, tag: f64, t: f64) {
        self.voice.score.release(tag, t);
    }

    /// Play one beatbox sound as soon as the mouth can make it.
    pub fn beat_hit(&mut self, step: &BeatStep) {
        self.scratch.clear();
        let hit = self.voice.clock + BeatPlayer::lead_in_with(step.id.as_str(), self.body, &mut self.scratch);
        self.scratch.clear();
        self.beat.gestures(step, hit, 0.18, &mut self.scratch);
        debug_assert!(self.scratch.len() <= MAX_SOUND_GESTURES);
        self.voice.schedule(&self.scratch);
    }

    /// The beat step under the playhead (−1 when the sequencer is stopped).
    pub fn beat_step(&self) -> i64 {
        self.beat.step_at(self.voice.clock)
    }

    pub fn telemetry(&mut self, out: &mut VoiceTelemetry) {
        self.voice.telemetry(out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::control::score::{ControlKey, Targets};

    #[test]
    fn a_body_change_keeps_the_score_storage_but_none_of_the_notes() {
        let mut e = Engine::new(48000.0);
        let pulse = Gesture::new(0.1, 0.8, 0.02, 0.03, 1.0, Targets::default().with(ControlKey::BREATH, 0.7));
        let ptr = e.score().gestures().as_ptr();
        for body in [BodyMix::FEMALE, BodyMix::CHILD, BodyMix::MALE] {
            e.schedule(&[pulse], 0.02, true);
            e.refuse(2);
            assert!(e.score().end > 0.8);
            e.set_body(body);
            assert_eq!(e.score().gestures().as_ptr(), ptr);
            assert_eq!(e.score().room(), GestureScore::CAPACITY);
            assert_eq!(e.score().end, 0.0);
            assert_eq!(e.score().dropped, 0);
        }
    }

    /// Review of #239: one call shifts `MAX_SCHEDULE` gestures at most, the plugin's work a note
    /// on its audio thread. (What lands in the score can't show it all: `GestureScore::add` drops
    /// and counts past its room one by one, the same result for more work.)
    #[test]
    fn one_call_shifts_at_most_max_schedule() {
        let mut breath = Targets::default();
        breath.set(ControlKey::BREATH, 0.5);
        let plan: Vec<Gesture> = (0..3 * GestureScore::CAPACITY).map(|i| Gesture::new(1.0 + i as f64 * 1e-3, 1.5 + i as f64 * 1e-3, 0.04, 0.05, 1.0, breath)).collect();
        let mut e = Engine::new(48000.0);
        let mut decoded = 0;
        let off = e.schedule_iter(plan.iter().copied().inspect(|_| decoded += 1), 0.03, true);
        // a schedule's worth, ending where it should (a whole score's would end later)
        assert_eq!(decoded, MAX_SCHEDULE);
        assert_eq!(e.score().size(), MAX_SCHEDULE);
        assert_eq!(e.score().gestures().last().map(|g| g.t0), Some(plan[MAX_SCHEDULE - 1].t0 + off));
        assert_eq!(e.score().dropped, (plan.len() - MAX_SCHEDULE) as u64);
        // and no more than the score has room for
        while e.score().room() > 100 {
            let n = MAX_SCHEDULE.min(e.score().room() - 100);
            e.schedule(&plan[..n], 0.03, false);
        }
        decoded = 0;
        let dropped = e.score().dropped;
        e.schedule_iter(plan.iter().copied().inspect(|_| decoded += 1), 0.03, false);
        assert_eq!(decoded, 100);
        assert_eq!(e.score().room(), 0);
        assert_eq!(e.score().dropped - dropped, (plan.len() - 100) as u64);
        // A full score must not even decode a single extra record.
        e.schedule_iter(plan.iter().copied().inspect(|_| panic!("decoded past the room")), 0.03, false);
        assert_eq!(e.score().dropped - dropped, (2 * plan.len() - 100) as u64);
        e.schedule(&plan, 0.03, true);
        assert_eq!(e.score().size(), MAX_SCHEDULE);
    }
}
