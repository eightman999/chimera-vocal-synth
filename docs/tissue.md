# A pressure-driven pair of vocal folds

[Using the singer](singing.md#sing-with-self-oscillating-folds) ·
[Mechanical update](../crates/chimera/src/sources/tissue.rs) ·
[Airway tests](../crates/chimera/tests/self_oscillation.rs)

The Tissue switch selects a lumped mechanical source. Each fold has an
inferior and a superior moving edge. With equal tension the two sides
mirror one another and only two degrees of freedom need solving. Unequal
tension activates all four. The airway reads the aperture and
returns the pressures on both sides of the glottis at every acoustic
step. No synthesised pulse, oscillator phase, audio sample or recorded
spectrum supplies the oscillation.

## From breath to motion

The starting point is the separated-jet model of
[Lucero and Gajo, equations 2.6–2.7](https://archive.intlpress.com/site/pub/files/_fulltext/journals/cms/2006/0004/0002/CMS-2006-0004-0002-a008.pdf).
Quantities are in centimetres, grams and seconds. For one reference
fold the moving masses are 0.125 and 0.025 g. Spring constants are
80,000 and 8,000 dyn/cm with a 25,000 dyn/cm coupling. Each dashpot
starts at 20 g/s. In reference coordinates the per-edge equation is

```text
(m/q²) x'' + (r/q) x' + k E(x) + kc (x - y) = c F
```

Here positive displacement opens the fold, y is the other margin's
displacement, q is a mechanical speed ratio and c is a compliance
multiplier. At a fixed posture the dashpots dissipate energy. The solver
updates velocity first with the damping term implicit, then position.
The displacement and the compression of the contacting portion have
separate [cubic spring laws](https://www2.ims.uni-stuttgart.de/EGG/pagem8.htm).
The contact stiffness starts at three times the local spring constant.

1. The resting half-gap varies linearly from front to back. Integrate
   the positive part over the length to get the opening. Only the
   remaining length contributes contact force. A slightly converging
   inlet (3 µm extra at rest) lets air act on the lower edge at startup.
2. With open inlet and outlet means a and b and a positive transglottal
   drop, the lower edge sees a separating load proportional to
   `Δp (1 - (b/a)²)` while a > b. The flow separates at the narrow end.
   The upper edge follows through the coupling spring. This phase
   difference can give the air positive net work over a cycle.
3. Both edges feel a component of the supraglottal pressure over their
   exposed lengths. See [Birkholz, equations 3–4](https://www.vocaltractlab.de/publications/birkholz-2011-interspeech-glottis.pdf).
   A slowly equilibrating backing pressure, half-area projection,
   near-closure regularisation and the 35 cm H₂O bounds are model choices.
4. Find the constriction of a slightly curved surface between the two
   edge openings. A thick, pressed edge tends toward a flatter profile
   in chest voice. The maximum bulge varies from 4% down to 1.3% of the
   mean width. These are tuning choices inspired by the role of
   [vertical thickness in closure](https://escholarship.org/content/qt55g9c5p9/qt55g9c5p9.pdf).
   Add a separately controlled posterior leak. This area
   feeds the existing airway port. Its momentum, wall and viscous losses
   and turbulence determine the flow. The tissue calculation supplies
   no second flow. A small area can let breath through even with the
   middle of the folds in contact.

## Left and right motion

For a balance setting a in [0, 0.12], take Q = 1 + a on the left and
1 − a on the right. Scale each fold's two restoring springs and the
coupling between its margins by Q. Divide each moving mass by Q. This
follows the mass and stiffness parametrisation in
[Döllinger et al. (2001)](https://www.isca-archive.org/maveba_2001/dollinger01_maveba.pdf).
In this implementation the collision force is shared equally, using the
mean displacement to calculate the half-gap. The opposing contact forces
are identical in the two outward coordinates. Each side experiences
additional internal damping where it is in contact.

The solver stores the mean and half-difference at each margin. The mean
sets the opening, the air load and the cycle measurements. The offsets
describe motion the opening alone cannot reveal. The
[motion snapshot](rust-engine.md) exposes both. After the balance dial
returns to zero, the model relaxes the tension difference and drops the
offsets when the mismatch falls below 10⁻¹⁰. The mean motion continues.
Comparing recordings alone cannot determine an individual's asymmetry.
[Mehta et al. (2011)](https://pubmed.ncbi.nlm.nih.gov/22225054/) found
no correlation between their asymmetry measures and spectral tilt in
the participants.

## Sustaining a sung note

The note, vibrato, register and effort drive posture and the mechanical
time scale. A reference pair at 8 cm H₂O runs at about 148.55 Hz.
A feedback controller compares a measured period with the requested
pitch integrated over that period. Its feedback factor is bounded to
0.55–1.28. A separate factor of 1 + 4.2 a², estimated from free-running
rates at fixed pressure, applies both before the first measured period
and throughout the note. Natural singing can also narrow the resting gap on
relaxed, lightly driven notes by up to 10 a². Neither action supplies
a periodic force. Timing jitter and loss variations are updated at
measured cycle boundaries. With Tissue on, the ordinary phase-driven
source is bypassed. A change of source slews the aperture for 4 ms.

A cycle requires two opening crossings of the lower edge with a prior
negative excursion and some positive work by air during the movement.
This event detector describes the model, not the perceived pitch or a
sample-by-sample proof of positive **net** work. It can miss weak or
irregular cycles. The measured rate drops to zero when cycles cease.
The scope and Growl use time since an observed crossing. Neither can
start another cycle. At low lung pressure or wide abduction the singer
may remain unvoiced. Increasing damping can also suppress vibration.

With Natural engaged, the singer coordinates attack, adductor recruitment,
breath support and release with those folds. Close and mid Japanese vowels
keep different tongue and lip targets when the jaw opens up high. The
short alveolar tap keeps its full strike with less force on both ramps.
During a voiced step, the default tension glide shortens by up to
12.5% on a rise and 26% on a descent. The effect fades on small changes
and leaves explicit glides longer than 30 ms alone. These performer
choices keep the score's note and syllable times.

## What the tests establish

Run these from the repository root.

```sh
cargo test -p chimera --lib sources::tissue -- --nocapture --test-threads=1
cargo test -p chimera --test self_oscillation --test mechanical_singing
cargo test -p chimera --test live_source --test singer_alloc
cargo test -p chimera --test engine the_voice_holds
cargo run --release -p chimera --example bench -- --tissue
cargo run --release -p chimera --example bench -- --asymmetric
```

The fixed-load test calls the two-mass step directly, with no pitch
controller, changing commands, noise, clocked source or resonator.
At 96 kHz and 8 cm H₂O it starts from rest and sustains about 148.55 Hz.
In the last half-second, the inferior displacement reaches about 0.49 mm
and the upper opening crossing trails the lower by about 1.07 ms. Work
done by air, dissipation and the change of stored energy balance to
within 0.2% of the input work in that run. Removing the pressure lets the
motion decay. Reapplying it starts the motion again. The suite compares
64, 88.2, 96 and 192 kHz with a 384 kHz reference.

At ±8% tension the same test gives about 144.71 Hz. Mirroring the
tensions swaps the trajectories while leaving the entire opening trace
unchanged. With the air off, even opposite initial velocities with zero
mean die away. The energy check includes both sides, including the work
of their common contact spring.

The full singer adds the subglottal and supraglottal tracts, time-varying
muscle commands and pitch control. The fixed-load energy balance is **not**
a conservation test for that entire active system. The model shares the
air load across the glottis. It does not resolve three-dimensional tissue
strain, individual muscle anatomy or a full unsteady jet. Fitting
harmonics from vowels cannot uniquely infer a person's anatomy.
