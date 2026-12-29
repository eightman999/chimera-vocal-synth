# The engine in Rust

*Design, 2026-11-05. Written before the port; the "Status" section at the end records what shipped.*

## Why

1. **JDAW.** JDAW (`~/jdaw/VISION.md`) is a native Rust engine with a web UI. CHIMERA joins it as a
   source module "once its DSP is ported to Rust" (principles 5, 9, 14). JDAW needs a headless,
   deterministic, real-time-safe library with no browser in it. Offline renders must equal
   real-time output (6), the engine must be able to use every core (7), and macOS and Linux must
   both work, with WASM for the web (8).
2. **Audio-thread headroom.** The TS engine uses 30–45% of one fast core in the AudioWorklet
   (male voice at 2× oversampling, the creatures at a similar cost). A slower laptop has little
   headroom left.

The UI lag is a separate problem. Measured in Chromium, it comes from the anatomy view's canvas
`blur()` filter (applied to every fill, every frame), not from the engine. It gets its own small
fix.

## Scope

Everything under `src/engine/` moves to Rust, and the TS engine is deleted, so there is one
source of truth and no drift. That covers the airway FDTD, the frequency-domain oracle, the human
anatomy and articulators, the gestural score, the glottis/valves/syrinx sources, the creatures,
the phonetics (IPA, CMUdict G2P, syllables, durations, planner, singing, beatbox, demo songs) and
the analysis code (FFT, LPC, YIN). The worklet's state machine (`src/worklet/processor.ts`: body
switches, creature switches, beat player, ordered replay) moves too, because JDAW needs that
behaviour as well.

These stay in TS:

- **UI-only code**: React, the canvas renderers, the creature drawing data (silhouettes and tube
  paths), the zustand stores, Web MIDI, and the live Sing controller (`ui/singing.ts`). The
  controller calls the Rust planners.
- **The browser audio graph**: the analysers and the close-mic chain, which use WebAudio nodes.

## Layout

```
Cargo.toml                 workspace
crates/chimera/            the engine (lib). deps: libm, serde(+derive), serde_json. No I/O, no globals but OnceLock tables.
crates/chimera-wasm/       cdylib for wasm32-unknown-unknown: a C ABI over chimera, no wasm-bindgen
crates/chimera-cli/        `chimera render …`: headless renders to WAV (replaces tools/render-*.ts) + calibration bins
src/engine/                (TS) thin typed facade over the wasm module: same names/types the UI imports today
```

Module tree of `chimera` mirrors `src/engine` 1:1 (`airway::network`, `anatomy::human`, …), so the
port can be reviewed file against file. `chimera::engine::Engine` is the old processor.

## Real-time contract (what JDAW needs)

- `Engine`, `HumanVoice` and `CreatureVoice` are `Send` and share no mutable state, so each can
  render on its own thread.
- **Steady-state rendering allocates nothing.** That covers `render(&mut [f32])`, control steps,
  geometry frames, noise-source lists, beat-sequencer gesture builds and telemetry snapshots,
  which all reuse buffers held in their structs.
- **Bounded state with defined overflow.** The gesture score holds at most
  `GestureScore::CAPACITY` (16 384) gestures. A gesture added past that is dropped and counted
  (the TS score had no bound). One `schedule` takes `MAX_SCHEDULE` (4 000) gestures at most,
  what the plugin can afford a note on its audio thread, and no more than the score's room; the
  rest is counted as dropped at once, without being shifted. Each accepted record is decoded
  and shifted directly into the score. A synchronous body change reuses the score's storage
  and resets its contents, end time and drop counter. A voice prepared off the audio thread
  owns a separate score for swapping into the plugin. The wasm record area holds as many,
  so the worklet sends a longer plan in pieces, the first with its message and then one a render
  quantum, all on the first piece's offset (a piece is minutes of speech, so they're in long
  before they play), and stops at the room (`engine_score_room`, `engine_refuse`). Whatever
  empties the score (a stop, a replacing plan, a body change, the beat stopping) drops the pieces
  still to come. Pruning compacts in place and keeps insertion order, which matters because
  blends sum in that order.
- **Commands that allocate.** These are meant for when nothing is sounding, or for a host that
  builds things off the audio thread:
  - a body switch (it builds a new airway network);
  - a creature switch;
  - the first `Engine::new` (it also loads the phonetics tables, so nothing initialises lazily
    on the audio thread later).

  Scheduling, releases, artic/source/gate changes and beat edits don't allocate.
- **Planners allocate** (text → gestures) and belong on a non-real-time thread: the main thread
  in the browser, an edit thread in JDAW. `plan_note_on` for live sung notes is small but
  allocates too; making it allocation-free is left for the JDAW integration.
- **Block-size independence.** `Engine::render` advances in fixed 128-sample sub-blocks, and the
  per-block work (beat-sequencer ticks) happens at those sub-block boundaries, which sit at
  absolute sample positions. The same commands at the same absolute sample positions therefore
  give the same samples whatever the host's block size. The TS worklet ticked once per host
  block, so a 48 000-sample offline block would have lost beats. Commands apply at the start of
  the next `render` call; a host that needs sample accuracy splits its block at the event.
  Within one human render, each control change starts a fresh geometry sweep.
  The first acoustic step also refreshes fixed sections and their series
  coefficients. Following steps can skip the stationary ends of the sweep.
  Every node still receives displaced air from its moving neighbours, and
  all wave, wall and filter states advance at the full internal rate.
  The public single-step API always refreshes the whole network.
- **Events out.** Responses go into a queue that the host drains after `handle`/`render`:
  `Ready { body, creature, n_ph, n_or }` after a voice switch, and `Planned { id, t0, end }` for a
  schedule that carries an id (the UI's timelines use `t0`).
- **Telemetry.** A snapshot is fixed-size and written into caller-owned buffers. Interval
  measures (RMS levels, the glottal scope's cycle capture) reset on each read; the struct docs
  mark which fields are which. Load measurement and message cadence stay in JS.
- **The human clock stops while a creature plays**, as before.

## Determinism

- **Repeatability (promised).** A given build renders the same samples every time, for any
  block size.
- **Cross-target identity (tested where possible).** All transcendental math goes through
  `chimera::math`, which wraps the pure-Rust `libm` crate at a pinned version. `sqrt` and the
  basic operations are IEEE-exact, and Rust never contracts to FMA on its own. A test renders
  fixed scenarios natively and through the wasm build and requires identical samples on
  x86-64 Linux. aarch64/macOS is untested here, so identity there is a goal, not a claim.
- **JS semantics.** `Math.min`/`Math.max` become `js_min`/`js_max`, which propagate NaN from
  either argument and order −0 below +0. Ternaries are ported as written. `Math.round` becomes
  `js_round`, which rounds halves up. The PRNG uses explicit wrapping `u32` arithmetic.
- **Precision.** State and gesture values are `f64` throughout; only output and telemetry are
  `f32`, as the TS `Float32Array`s were.
- **No FTZ/DAZ where identity with the browser matters.** Flush-to-zero and denormals-are-zero
  change the samples, and the engine already flushes silent state itself. The plugin gives this up:
  nih-plug forces flush-to-zero, and a plugin has no browser to match (`docs/plugin.md`).

## Port fidelity

The port is literal. It keeps the same equations, the same operation order, the same constants,
the same PRNG seeds, and the same container order where order decides random-number
consumption or sums (noise sources, gestures). It retunes nothing. The checks:

1. **Golden comparison against the TS engine, before the TS engine is deleted.** Each
   `tools/golden/<area>.ts` runs the TS engine on fixed scenarios and writes fixtures, and the
   Rust tests compare against them.
   - Numeric outputs (geometry, area functions, plans, G2P, syllables) must agree to 1e-9
     relative, with an absolute floor near zero. Plans and G2P must agree exactly in structure.
   - Audio is compared on scenarios with events throughout (artic changes, releases, cancels,
     calls, body switches), not just at the start. Renders must agree sample for sample (≲1e-6
     of peak) until a discrete decision flips on a last-ulp difference between V8's libm and
     Rust's. After that, every 10 ms window's RMS must agree to 0.05 dB, and onset/release
     timing, silence, pitch and closures are covered by the ported behavioural tests. Any
     divergence before an event is investigated, not tolerated.
   - With the TS engine gone, the fixtures record what it did (`crates/chimera/tests/golden/README.md`).
     The human-voice audio can be re-blessed from the Rust engine (`CHIMERA_BLESS=1`).
2. **The existing bun tests** (resonances against analytic values, FDTD against the chain
   matrix, stability, formants, closures, singing behaviour) are ported to `cargo test` with
   the same thresholds.
3. **The app's e2e smoke test** (`tools/e2e.ts`) runs against the wasm build and stays green.
4. **Benchmarks** measure native and wasm real-time factors against the TS numbers taken
   before the port.

## The browser boundary

- **One wasm module.** The main thread compiles it once and passes the `WebAssembly.Module` to
  the worklet in `processorOptions` (structured clone). Each side instantiates it
  synchronously. The import object is empty: no WASI and no JS glue. A build check asserts the
  artifact has no imports.
- **Startup ordering.** The wasm module must be ready before any UI module that calls into it
  runs, because `ui/singing.ts` builds syllables when it loads. `main.tsx` awaits the module,
  then imports the app. A failure shows a retryable error screen.
- **Audio thread (worklet).** The exports are C ABI with numbers and pointers only, over one
  engine handle.
  - Engine-owned buffers have a stable address for the engine's lifetime: an output buffer of
    up to 4 096 frames, a command scratch area, and the telemetry block. JS re-creates its
    typed-array views whenever `memory.buffer` has changed, and copies telemetry before the
    next call.
  - Gestures cross as fixed 296-byte little-endian records, layout version 14. The definitions
    in `crates/chimera-wasm/src/lib.rs` and `src/wasm/wire.ts` agree on the following fields.
    - Eight `f64`s for t0, t1, rampIn, rampOut, strength, speed, releaseHold and tag
    - 24 `f64` targets in `ControlKey` order
    - A u8 label length, 24 bytes of UTF-8 and three bytes of padding
    - An `f32` ringBase at byte 284, zero for an absolute target
    - An optional `f64` vibratoScale to retain the singer's envelope during live depth edits

    NaN marks an absent optional or target. Labels are cut at a character boundary.
    Version 9 appends `thickness`, `tube`, `fossa` and `take` to `engine_set_body`
    and puts `onset` and `chest` at source indices 22 and 23. Version 10 appends
    `tissue`, `upperMass`, `foldCoupling`, `foldDamping` and `restGap` in the
    source scratch area at 24–28. Version 11 appends `foldAsymmetry` at 29.
    Version 12 adds `abdomen` at index 30. Version 13 adds `larynxHeight`
    in reference cm at 31 and `pharynxWidth` as a ratio at 32. The value buffer
    now holds 40 doubles (`VALUE_SLOTS`). The 33 source entries and 17 articulation
    entries share that space. Check the layout version before writing it.
    Version 14 uses four bytes of former padding to keep a share of the live
    Ring control on partially styled vowels. Every writer sets those bytes on
    every record. These versions all keep the gesture size unchanged.
  - `engine_pharynx_width` returns the current lateral scale as a double.
    The worklet includes it with ordinary human telemetry. The display supplies
    this scale to the frame, area and transfer requests and their cache keys.
    Absence means 1, including after leaving Sing. The larynx's actual position
    already travels as articulator 12. The telemetry block layout is unchanged.
  - The optional [self-oscillating source](tissue.md) exposes two wrapping `u32`
    counters. `engine_tissue_steps` counts mechanical integration steps including
    unvoiced intervals. `engine_tissue_cycles` counts detected periods of the inferior
    edge. Compare the differences within the same voice, treating them as unsigned.
    Rebuilding the voice starts fresh counters. Switching sources preserves the totals.
    `engine_ventricular_area` returns the moving false folds' physical aperture
    in cm² including the residual gap, or zero while inactive. This scalar
    observation is independent of the true folds' cycle counter and preserves
    the existing motion and gesture record layouts.
    `engine_tissue_motion` returns twelve `f64` values. Each pair gives the inferior
    edge first. Pairs 1–4 are mean displacement (cm), half-gap at mid-length (cm),
    mean velocity (cm/s) and air force per fold (dyn). Pairs 5–6 are displacement
    and velocity offsets, each (left − right) / 2. Add to the mean for the left
    edge or subtract for the right. The gap is signed, with negative values for
    compression. The values are in the reference
    fold's coordinates. Copy the returned buffer before another call. Reading the
    snapshot never advances the simulation or requests ordinary telemetry.
    While the Balance page is open the worklet reads one snapshot after
    each render quantum. The optional `foldMotion` field on the ordinary
    message holds six groups of four floats in reference mm, lower left,
    lower right, upper left, upper right. The two axes of each plot refer
    to the same instant. Changing the body discards a partial group.
    `engine_breath_motion` returns four `f64` values. In order they are rib and
    abdominal volume change in fractions of vital capacity from relaxed expiration,
    inspiratory effort on a descending leap, and the bounded change to driving
    pressure from the mechanical model before the Natural × Lungs mix.
    The two pressures use cm H₂O. At full support with 8 cm H₂O set, 50%
    Natural and 100% Lungs, half of that fourth value reaches the drive
    before the separate low-volume falloff. Read the four values before
    another call. A voice without an active respiratory
    model returns four zeros. The worklet sends the optional `breathMotion`
    as four floats with ordinary telemetry only while the Ribs view is observed.
  - The worklet scope has no `TextEncoder`/`TextDecoder`, so a tiny UTF-8 helper handles
    labels and ids.
- **Main thread.** Rich, non-real-time calls are JSON in and out through `serde_json`:
  - planning, G2P and syllables;
  - the anatomy model: frame, transfer function and formants, the `P`/`unP` template maps,
    scale, tube node positions, and branch → drawing position;
  - the creature, beatbox and vowel catalogues.

  For the multi-megabyte English dictionary, `chimera_load_english` takes a borrowed
  UTF-8 buffer. It validates the bytes before replacing the dictionary. The caller
  frees the buffer after the call. The index stores one offset per occupied slot
  into a single copy of the text. The existing `g2pLoad` JSON call remains available
  to older callers, and the page uses it if the loaded engine lacks the new export.
  Neither path runs in the worklet.

  The TS facade gives the UI the types it uses today. Creature drawing data stays in TS.
- **Faults.** The crate is built with `panic = "abort"`, so a panic in the worklet traps. The
  processor then outputs silence for good and posts one error. The main thread may build a new
  node, which restarts playback state: score, clocks and beat. There's no attempt at seamless
  recovery.

## Build

- `dev`, `build` and `test` all start with `bun run wasm`. It builds the release library
  for `wasm32-unknown-unknown` and copies it to `src/wasm/chimera.wasm`. Vite imports it
  with `?url`. See [the wasm script](../package.json) for the exact command.
- `cargo rustc --lib` sends [`--compress-relocations`](https://lld.llvm.org/WebAssembly.html)
  to the browser library's linker. It removes padding from instruction operands once the
  linker knows their final values. This changes code offsets, so use ordinary `cargo build`
  for a WASM build with debug information. Native builds use their usual flags.
- `bun test` keeps the TS-side tests (the codec, the facade, and the e2e run against the built
  app). `cargo test` holds the engine tests.

## What JDAW gets

`chimera` as a path or git dependency:

- **`Engine::new(sample_rate)`** with:
  - commands as methods: `set_body`, `set_artic`, `set_source`, `set_gate`, `schedule`,
    `release`, `stop_speech`, `set_beat_*`, `beat_hit`, `set_creature`, `set_creature_params`,
    `play_call` and `stop_call`;
  - `render(&mut [f32])`;
  - `telemetry` / `creature_telemetry`.
- The voices directly: `HumanVoice`, `CreatureVoice`.
- The planners: `plan_phrases`, `plan_song`, `plan_note_on/off`, `lyrics_to_syllables`, and
  `EnglishG2P` with a dictionary given as `&str`.

JDAW's eventual module trait (note-on/off with lyrics and expression read from the notes) is an
adapter over these, written when JDAW's module interface exists. Designing it now would be
speculative (JDAW principle: generality must earn its place).

## Tools

- `render-speech`, `render-text`, `render-song`, `render-beatbox`, `render-creature` and
  `render-vowels` become `chimera render <kind> …`, which writes a WAV. The spectrogram PNG stays
  a TS tool (`tools/spectrogram.ts in.wav out.png`, reusing `tools/lib`).
- `calibrate-vowels` and `calibrate-consonants` become `chimera calibrate vowels|consonants`,
  because they regenerate committed data.
- `gen-syrinx-table` and `gen-ipa-nfc` stay TS, because neither drives the engine. The NFC data
  comes from the JS engine's ICU.
- `speech-diagnostics` (nasal leakage, formant undershoot, bandwidths, pitch) becomes
  `chimera diagnose`, because it's a measurement tool for future tuning.
- The one-off explorations are deleted: `proto-vowel`, `explore-syrinx`, `measure-closures`,
  `measure-consonants` and `draw-anatomy`. Their findings are already in the code and the
  commit history.

## Review

A design review (Codex, 2026-11-05) changed several points: block-size independence of the
beat sequencer, the bounded score and the list of allocating commands, latching faults instead
of rebuilding on the audio thread, determinism claimed only as tested, the event and telemetry
contract, the ABI layout, facade gaps and startup ordering.

It also suggested keeping G2P, planning and songs in TS for now. That suggestion was declined:
- the beat sequencer runs in the engine and needs most of the planner core (inventory, oral
  gestures, vowel targets);
- JDAW's headless core (principle 4) has to sing lyrics on notes (principle 15);
- phonetics split across two languages would drift.

The worklet's per-block replay budget stays out of Rust, because commands apply at the next
render call and so it isn't needed.

## Status (what shipped)

**Crates**
- `crates/chimera`: the engine.
- `crates/chimera-wasm`: the browser ABI (about 1 MB of wasm, no imports).
- `crates/chimera-cli`: the `chimera` CLI.

**Browser**
- `src/wasm/` holds the facade and codec.
- `src/worklet/processor.ts` runs on the wasm engine.
- `src/engine/` (the TS engine) is gone.

**Verification**
- **Golden fixtures** from the TS engine (`crates/chimera/tests/golden/README.md`):
  - human voice: within 1e-9 of peak over every render;
  - creatures: within 2e-10, including the chaotic and self-oscillating modes;
  - plans and beat sequences: bit-exact apart from 1-ulp `f0` values;
  - G2P, IPA and syllables: exact on about 3 200 cases;
  - geometry: within 8e-14 relative; analysis (transfer functions, formants, FFT, LPC): within
    1e-10 relative (the UI's dB curve 9.7e-11, formants 1.1e-12).
- **The bun tests** that were about the engine are now `cargo test`s with the same thresholds.
  The UI's live paths (Sing keys, worklet ordering, creature telemetry layout) run on the wasm
  build.
- **Native and wasm** render bit-identical samples on x86-64.
- **Block size:** a full session (sequencer, body switch, held note) is bit-identical in blocks
  of 1 to 48 000 samples.
- **Allocations:** counted through the audio-thread ABI, from idle into labelled speech, the
  sequencer and a creature. There are none.
- **CLI renders** match the old TS tools to under 1e-6 of peak.

**Speed** (Ryzen 7 8745HS)
- Male voice at 2× oversampling, rendered offline: 46% of a core for TS in Chromium, 32% for
  wasm in Chromium, 19–21% native.
- Engine load in the running app: human 40% → 29%, creatures roughly halved (seal 56% → 28%).

**Where it differs from the design above**
- **Commands are methods** applied at once, not a `Command` enum. The worklet's body/creature
  pending queues and per-block replay budget are gone, since ordering is the call order.
- **Schedules return their clock offset**, and the worklet posts `ready`/`planned` itself, so
  there is no event queue.
- **The FDTD step uses checked indexing.** `get_unchecked` gained nothing measurable, and it
  relied on an invariant that safe callers could break.
- **Only the human-voice audio fixtures can be re-blessed.** The others record the TS engine.
- **Vowel calibration isn't bit-reproducible.** `chimera calibrate vowels` moves 7 posture
  values by ±0.001–0.002: last-ulp math differences, amplified by Nelder–Mead on flat minima.
  The committed table is kept, so the voice is unchanged.

**Open**
- **Determinism on aarch64/macOS** is untested.
- **Performance beyond TS parity.** Exactness with the TS engine ruled out reciprocal
  multiplies and similar changes in the FDTD step. That's possible now, with a re-bless.
- **Real-time planning of speech and songs.** Live notes don't allocate (`control::singer`, over
  `plan_note_on_into` and friends); `plan_utterance` and `plan_song` still do.
