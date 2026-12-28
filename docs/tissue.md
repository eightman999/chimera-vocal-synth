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
   The backing pressure follows the local mean. A depth projection
   near one half, near-closure regularisation and 35 cm H₂O safety
   bounds are model choices.
4. Find the constriction of a slightly curved surface between the two
   edge openings. A thick, pressed edge tends toward a flatter profile
   in chest voice. The maximum bulge varies from 4% down to 1.3% of the
   mean width. These are tuning choices inspired by the role of
   [vertical thickness in closure](https://escholarship.org/content/qt55g9c5p9/qt55g9c5p9.pdf).
   Add a separately controlled posterior leak. This area
   feeds the existing airway port. Its momentum, wall and viscous losses
   and turbulence determine the flow through the port. A small area can
   let breath through even with the middle of the folds in contact.

## Air displaced by the walls

A vibrating wall changes the volume available to air. The existing port
continues to carry the jet. In CHIMERA the walls add signed volume
velocities to the two adjacent acoustic nodes. We choose this split so
the work exchanged with the air matches the work done on the folds.
The same opening and exposure factors determine both pressure loading
and volume displaced. For lower and upper reference areas A and B,
exposed fractions e and f, jet transfer coefficient t and common-pressure
projection h, the force per fold and the flow into each node are

```text
F₁ = A [t (p₁ − p₂) + h e p₂]          F₂ = B h f p₂
U₁ = −2 A t v₁                         U₂ = −U₁ − 2 h (A e v₁ + B f v₂)
```

Both pressures are relative to the backing. The velocities are the
two sides' means. Positive velocity opens the slit, taking up air. With
forward flow and pressures inside the bounds, the exchange of work at
this step satisfies `p₁ U₁ + p₂ U₂ = −2 (F₁ v₁ + F₂ v₂)`. This checks the
signs and projections at the interface. It is a local identity, with no
claim of global energy conservation for the finite-step solver or for
the pressure limiters. In reverse flow the differential component is off.
The common component remains available to each exposed margin.

For the shape along the length we use the spatial factor in
[Birkholz (2019), equation 3](https://www.vocaltractlab.de/publications/birkholz-2019-interspeech.pdf).
Averaging `sin(π y/L)` between the fixed ends gives 2/π. Here the
masses determine motion over time. Effective length, transverse size and displacement restore
the physical volume after the unit-area equations. A linearly moving
surface gives h = 0.5 at modest tension. At high stretch we reduce h
smoothly to 0.325 as the speed ratio times the length ratio rises from
1.25 to 2.6. The direction is motivated by
[the thinner medial surface at higher cricothyroid activation](https://escholarship.org/content/qt55g9c5p9/qt55g9c5p9.pdf).
The depth law and its end points are engineering assumptions. Below
0.1 cm H₂O of lung pressure, both sides of this acoustic coupling fade
to zero. A closure with no breath can move tissue in silence.

## The false folds

With Tissue and Growl together, [two more moving edges](../crates/chimera/src/sources/ventricular.rs)
represent a symmetric pair of ventricular folds above the true pair.
The front-to-back length is 1.3 cm and the loaded depth is 0.24 cm at
reference size. Each edge has mass 0.05 g, stiffness 9.7 N/m and
damping 0.0075 N·s/m, starting values from
[Bailly et al. (2014), Table 5](https://lab3sr.gricad-pages.univ-grenoble-alpes.fr/people/bailly/pdf/Bailly_etal_JSLHR2014.pdf#page=15).
That example uses 4500 Pa. It does not establish these settings for an
ordinary sung vowel. The geometry, inter-edge spring, cubic elasticity,
contact, jet separation and motor response here are modelling choices.

Growl brings the edges together over about 12 ms. A wide glottal
opening for a consonant relaxes the constriction. At lower effort a
slightly wider gap leaves more drive for the true folds. Only a forward
jet with a positive pressure drop drives the upper pair. Its lower
edge feels the jet while the slit converges. The upper edge follows
through the inter-edge spring. No input to that motion specifies a
period, phase or multiple of the note.

The tract already includes a resting ventricular section. For its area
A₀, moving slit area A, adduction g, depth d and width w, write
Dₙ = g max(0, A⁻ⁿ − A₀⁻ⁿ). The single flow solve at the glottal port
includes these series terms, in addition to the true slit.

| Added term | Coefficient |
| --- | --- |
| Inertance | ρ d D₁ |
| Viscous resistance | 12 μ d w² D₃ |
| Quadratic pressure loss for U abs(U) | (0.37 + 1) ρ D₂ / 2 |

The last term assumes the glottal entrance coefficient and free jet
expansion. Keeping the two slits separate preserves the true slit area
used for aspiration and the displayed trace. Viscous losses matter when
the upper edges approach contact. Omitting them in a development trial
could stall the lower pair on a quiet 180 Hz vowel.

We neglect storage between the pairs. Estimate the intermediate pressure
from the previous half-step's velocity head ρ D₂ U² / 2. Cap this drop
at 96% of the available forward difference and at 35 cm H₂O. Fade its
fraction r smoothly below a total difference of 0.1 cm H₂O, since the
jet can still be flowing at a pressure reversal. The true folds now
open into pₘ = r p₁ + (1 − r) p₂. To exchange work at that pressure,
transfer r (U₂ − Q) from the upper node to the lower one, where Q is
the rate at which both ventricular walls draw volume. This preserves
the sum of the two nodal flows and pays for the moving walls once.
It is a local power balance. The estimated drop omits independent
ventricular cavity dynamics and the full pressure recovery studied by
[Bailly et al. (2008)](https://doi.org/10.1121/1.2977740).

The [two-pair test](../crates/chimera/tests/ventricular.rs) counts
true-fold openings, observes the ventricular area and checks the
radiated sound separately. Near 150 Hz on **ɑ** the second pair can
lock to alternate cycles, a pattern observed in
[one singer](https://doi.org/10.1121/1.3365220). At 300 Hz on **u** in
another body it runs near 90 Hz. These are outcomes of two simulated
loads. They do not validate a particular singer or every type of rasp.
At zero Growl the extra load decays away. With Tissue off the pulse
source keeps its original growl.

## Shaping the lower throat

The larynx height control shifts the blended target just before the
usual range limits and critically damped muscle response. The height
retains its motion during the second geometry pass that resolves tongue
contact for the natural mechanical singer. Lateral pharyngeal motion
changes the area law while preserving the side-view contour, the tongue
and closures. Its time constant is 35 ms. The scale is maximal near the
top of the epilarynx and fades over the next three reference centimetres
or by the velum, whichever comes first. The 2D model approximates lateral
motion through area, without reconstructing a 3D muscle field.

These two controls can be changed independently. The observations behind
this choice include the different effects of pitch and loudness on
[larynx height and pharynx width in 12 singers](https://journals.plos.org/plosone/article?id=10.1371/journal.pone.0153792).
[Male singing students](https://journals.plos.org/plosone/article?id=10.1371/journal.pone.0132241)
lowered the larynx by 8 mm on average and increased lower pharyngeal
area by 21.9% during classical singing relative to speech-like phonation.
[A study of female singers](https://pubmed.ncbi.nlm.nih.gov/39117519/)
reported a different pattern of area ratios. None of these means sets
a singer's default. Even the perception of dark tone may depend on
[the lips](https://sail.usc.edu/publications/files/Lynn-JASAEL2021.pdf).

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
relaxed, lightly driven notes by up to 19 a². Neither action supplies
a periodic force. Timing jitter and loss variations are updated at
measured cycle boundaries. With Tissue on, the ordinary phase-driven
source is bypassed. A change of source slews the aperture for 4 ms.

A cycle requires two opening crossings of the lower edge with a prior
negative excursion and some positive work by air during the movement.
This event detector describes the model, not the perceived pitch or a
sample-by-sample proof of positive **net** work. It can miss weak or
irregular cycles. The measured rate drops to zero when cycles cease.
The scope uses time since an observed crossing. It cannot start another
cycle. At low lung pressure or wide abduction the singer
may remain unvoiced. Increasing damping can also suppress vibration.

With Natural engaged, the singer coordinates attack, adductor recruitment,
breath support and release with those folds. Close and mid Japanese vowels
keep different tongue and lip targets when the jaw opens up high. The
short alveolar tap keeps its full strike with less force on both ramps.
During a voiced step, the default tension glide shortens by up to
12.5% on a rise and 26% on a descent. The effect fades on small changes
and leaves explicit glides longer than 30 ms alone. These performer
choices keep the score's note and syllable times.

On a held, scored note the singer can prepare for part of the expected
breath pressure at the note's middle. A short-lived cache preserves the
planned swell after past gesture knots are pruned. Rapid changes of pressure
and changes in muscle activation still perturb the pitch. A delayed negative
feedback loop approximates a [laryngeal reflex](https://pubmed.ncbi.nlm.nih.gov/12051447/).
It stores the last 74 ms of motor activity at 32 equally spaced points. The
delay and strength are modeling choices. The fold forces have no clocked
vibrato input. The singer can still ask for a deliberate vibrato.

**Vib pulse** moves the air supply in time with that vibrato. The
pressure actually delivered to the airway still includes the swing,
as does effort. For a scored Tissue note, the motor estimate of extra
stretch divides out just this deliberate pressure ratio. Otherwise
the same oscillation would act once through the air and again as a
pitch command, particularly on low notes. Breath support, the gate
and the smaller variations of effort remain in the estimate. Pressure
can still pull the folds away from the requested period.

[High-speed tracking during vibrato](https://doi.org/10.1121/10.0041893)
found upward movement with rising fundamental frequency in sustained
/iː/ among ten classical singers. The tracking gave relative motion.
It provides no fixed distance to add to every singer's vocal tract.
The pressure alignment on this dial is a performance choice.

Above a requested 9 cm H₂O the singer opens lips and jaw further on
open vowels, making more room in the pharynx and lowering the larynx.
[Loudness and articulation in sung /a/](https://journals.plos.org/plosone/article?id=10.1371/journal.pone.0153792)
motivates the direction. Only a scored vowel with the necessary joints
free has this extra opening. On an oral voiced fricative, up to half
of the requested glottal opening goes into the posterior gap, where
flow can increase without forcing the vibrating edges apart. The split
is a synthesis parameter. It leaves the glottal fricative alone.

## Breath support

With Tissue, Natural and Lungs engaged, the [chest wall](../crates/chimera/src/voice/respiration.rs)
follows net lung flow. The controller uses the same air consumed and
replenished by the airway. Ribs and abdomen contribute separately to
the change in volume from relaxed expiration. Write this change in
fractions of vital capacity as V and the abdominal share as a.
An internal displacement x can move volume between the compartments.

```text
R = (1 − a)V + x
A = aV − x
kR R + nR dR/dt + pR = kA A + nA dA/dt + pA
```

Both walls are Kelvin–Voigt elements under the same pressure. The muscle
pressures pR and pA are positive for expiration. The implicit solution
for x uses the measured change of V at each control step. Static
stiffness is distributed as 20/(1−a) and 20/a cm H₂O per unit of V,
with relaxation times of 105 and 43 ms. The test for the wall pair
balances muscle work, pressure work, spring energy, viscous loss and
the numerical loss of backward Euler. It includes an exchange with
fixed V. This accounting covers the two passive walls.

The static component enters the combined respiratory recoil only once.
A [nonlinear pressure–volume curve](https://www.uclahealth.org/sites/default/files/documents/2016%20Zhang%20Respiratory%20laryngeal%20coordination.pdf)
has its zero at 35% vital capacity and local compliance of 1 ml/Pa
in the reference body. A delayed muscle command opposes this pressure.
The support setting determines how much recoil remains. Brief additional
inspiratory activity on a connected descent follows the direction seen
in [dynamic MRI of pitch jumps](https://pmc.ncbi.nlm.nih.gov/articles/PMC7775092/).
The control also caps its pressure change and fades it in with the voice.
It retains the original low-volume limit on a long phrase. The last
value of `breath_motion()` reports the mechanical pressure correction
before blending. The product of Natural and Lungs interpolates between
the simple and mechanical pressure ratios. The Ribs screen's CHECK
instead shows the third value, the inspiratory effort on a descent.

In expiration the command opposing recoil follows it with a 92 ms
time constant. With increasing inspiratory flow this shortens to 25 ms.
Flow and dynamic wall load each have a 21 ms filter. A brief opening
of the folds can therefore lower the supply pressure into the following
vowel, even with a fixed pressure setting. The pressure just below the
folds also depends on tracheal flow and acoustic waves.

These times are modeling choices. Rothenberg examined
[active pressure changes with little transglottal flow](https://www.rothenberg.org/Breath-Stream/3.htm)
and [passive responses to a change in resistance](https://www.rothenberg.org/Breath-Stream/4.htm)
in plosive production. Neither experiment measured the recoil controller
during an intervocalic /h/ in singing.

The 35% default on **Abdomen** is independent of the relaxed lung
volume. [Measurements of rib and abdominal motion](https://pmc.ncbi.nlm.nih.gov/articles/PMC4861272/)
informed this starting proportion. They do not determine either wall's
passive stiffness, the share for a particular singer or any of the
control time constants. Those are assumptions of the model. The pelvis,
legs and feet do not impose a direct change in pitch.

## What the tests establish

Run these from the repository root.

```sh
cargo test -p chimera --lib sources::tissue -- --nocapture --test-threads=1
cargo test -p chimera --lib voice::respiration
cargo test -p chimera --lib sources::ventricular
cargo test -p chimera --test ventricular
cargo test -p chimera --test self_oscillation --test mechanical_singing
cargo test -p chimera --test contact_height --test tract_placement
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
