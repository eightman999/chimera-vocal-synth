# From breath to a stable sung vowel

Choose **Solo**, turn on **Tissue** and enable the lungs, natural movement and breath
support. Try a held vowel after a rest, then two vowels joined under the same breath.
The initial consonant can pass air before the folds have done enough work to sustain
a tone. A pitch change on its own should not start another breath.

## What changes during the attack

The mechanical source already receives pressure and acoustic feedback from the two
airways. Three controls prepare it. They run on the existing gesture and tissue clocks.
For the respiratory and posture model, see [The singer and the microphone](whole-body.md).

* **Adduction.** The back of the glottis can still pass air while the vibrating edge
  approaches contact. Length and the difference between the two end separations in
  the BodyParts3D ligament model give a wedge of about 13.30 × (5.66 − 1.62) / 2 =
  26.9 mm². This static geometry supplies a scale. We take up to 12% of 0.268 cm²,
  scaled with the body, and give 40% to the edge and 60% to the posterior gap.
  The two time constants are 26 and 42 ms at reference size. The effect ends by
  180 ms. An existing larger opening wins, a closure can block the extra gap,
  and an extreme Onset setting suppresses it. These fractions and decay times are
  design choices. [Shiba and Chhetri](https://pubmed.ncbi.nlm.nih.gov/26690882/)
  describe the different closure trajectories for breathy and pressed onsets.
* **Length and tension.** On the first held note, retain the signed preparation in the
  score as a residual cricothyroid rotation. The tilt stays within ±0.010 rad. The
  projected insertion lever divided by ligament length is about 11.48 / 13.45.
  The small-signal gain uses 13.5% strain per octave, based on the
  [first octave in a study of professional singers](https://pubmed.ncbi.nlm.nih.gov/29114888/).
  Lengthening changes in the next octave. We use this slope only for small corrections.
  The 30 ms response is an approximation informed by
  [a canine experiment](https://pubmed.ncbi.nlm.nih.gov/9297670/). The tilt changes
  the tissue's tuning parameter. Airflow and tissue movement determine the resulting
  cycles. The model waits for eight cycles, then accumulates 70 ± 40 ms weighted by
  voicing before relaxing the command with a 40 ms time constant. Those timing rules
  remain hypotheses. The scored opening and the residual share the same excursion.
* **Expiratory effort.** Use only the missing part of a planned swell. The abdominal
  drive rises with pitch between 135 and 275 Hz. A deliberately quiet start, a
  consonant or a release can suppress it. The prepared pressure and the measured
  wall contribution overlap, so use the larger compensation once. If a score arrives
  in pieces, a later breath point can complete the plan. Cancelling the score clears
  the preparation.

The length and effort terms require the opening intonation cue. Their weight rises
with note length from 380 to 700 ms and falls to zero by 420 ms of phrase age.
Legato intonation, tagged consonant pitches and unpitched speech have separate paths.
There is no extra waveform, starting impulse or gain envelope on the recorded signal.

## What the measurements mean

We compared builds with SHA-256 prefixes `f2d481a4940f` and `b1dca274f8b3`.
The second includes the body and the airway optimization. No virtual mic was used.
The following are development measurements. They do not establish perceived naturalness.

We used the first sustained sound per straight long-tone file in the local
[VocalSet corpus](https://doi.org/10.5281/zenodo.1442513) by Wilkins, Seetharaman,
Wahl and Pardo ([CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)).
Of 100 recordings, 66 from 17 singers had usable starts and steady
parts. For comparison, each synthetic body sang /a e i o u/ with eight takes per
vowel at 16, 44.1 and 48 kHz, using 9 cm H₂O, support 0.85 and no vibrato.
Each note lasts 1.5 s. These are pooled medians, with repeated observations of
singers and of settings. The two body templates do not identify individual singers.

Resample to 16 kHz, high-pass at 55 Hz, and sample a 20 ms RMS window and 40 ms
normalized autocorrelation every 5 ms. Time zero is the start of 25 ms above
−20 dB relative to the sound's own median at 450–800 ms. A valid pitch requires
correlation ≥ 0.72, level ≥ −24 dB and 76–700 Hz. Report the first 100 ms run
within ±3 dB, ±35 cents or both, relative to the steady part, capped at 500 ms.
The times measure settling after acoustic onset. Beat latency and pitch accuracy
against the score require separate checks.

| Source | Accepted | Level (ms) | Pitch (ms) | Both (ms) |
|---|---:|---:|---:|---:|
| Recordings, male | 31/55 | 215 | 210 | 340 |
| 130 Hz, previous | 114/120 | 210 | 47.5 | 210 |
| 130 Hz, current | 105/120 | 195 | 190 | 245 |
| Recordings, female | 35/45 | 140 | 150 | 185 |
| 260 Hz, previous | 109/120 | 340 | 10 | 340 |
| 260 Hz, current | 116/120 | 85 | 150 | 170 |

The leading-noise screen excludes starts with a 90th percentile above −32 dB
at −180 to −40 ms. This also excludes some synthesized breaths. Moving its end
to −80 ms admits all 240 synthetic cases. Pitch then takes 50 → 197.5 ms at
130 Hz and 10 → 150 ms at 260 Hz. Joint times are 207.5 → 250 and 307.5 → 170 ms.
The higher voice now builds level too quickly. Over a wider 96–525 Hz stress
panel the original screen admits 134 → 131 of 200 and the shorter screen
178 → 182. All synthetic exclusions in those panels came from leading sound.

### A separate check after selecting the build

We kept the first /a/ and /i/ long tones at pp and forte separate from development.
The 80 recordings can contain the same people. Only four straight examples from
three people survived the steady-tone screen. The median absolute error of the
joint time decreased from 110 to 100 ms, while pitch error increased from 120 to
170 ms. This group is too small to rank the builds.

For 38 examples with sustained pitch modulation from 15 people we also tested a
fixed 55-cent, 5.5 Hz vibrato. We chose this analysis after examining the real
recordings and before measuring either synthesizer. A 10 ms hop and a 180 ms
forward average reduce sensitivity to vibrato phase. Aggregating the absolute
time differences within singer and then across singers, the joint error fell
from 115 to 65 ms. Without averaging it **rose from 140 to 165 ms**, with
13 → 8 synthetic misses and 16 recorded misses by 500 ms. The forward window
looks ahead. Its leading edge gives no real-time estimate of onset latency.
The present model still has trouble matching the first few cycles of individual
voices. No recordings or trained parameters are distributed with the engine.
