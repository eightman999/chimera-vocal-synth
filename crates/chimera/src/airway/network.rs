//! Branched airway acoustics: staggered-grid FDTD transmission-line network.
//!
//! Nodes carry pressure p (dyn/cm²) and a volume V = A·Δ; branches carry volume velocity
//! U (cm³/s) between two nodes. Leapfrog in time: branches update U(n+½) from p(n), then
//! nodes update p(n+1) from U(n+½).
//!
//! Branch momentum: the state is Φ = L·U (∝ particle velocity), so as a branch closes
//! (L → ∞) its volume flow goes to zero without remembering stale momentum. Update solves
//!   (L/T)·U' + R·U' + k·|U'|·U' = Δp + Φ/T      (exact quadratic, k = kinetic loss)
//! with Borda–Carnot expansion loss k = ρ/2·(1/A_up − 1/A_down)² chosen by flow direction.
//!
//! Node continuity (moving walls included):
//!   (V/ρc²)·dp/dt = ΣU_in − ΣU_out − U_wall − dV/dt
//! Yielding walls: per-node mass–spring–damper per unit area, times wall area (perimeter·Δ).
//! Radiation: Flanagan parallel R–L load at open ends; output is d/dt of radiated flow.
//!
//! Real time: `step()` and the control-rate setters allocate nothing.

use crate::math::{PI, Rng, cbrt, exp, js_max, js_min, sqrt};
use crate::physics::{C_SOUND, MU, NU, RE_CRIT, RHO, RHO_C2, WallParams};

/// Initial cross-sectional area(s) of a tube.
#[derive(Clone, Debug)]
pub enum Area {
    Uniform(f64),
    Profile(Vec<f64>),
}

#[derive(Clone, Debug)]
pub struct TubeSpec {
    pub name: String,
    /// number of sections (pressure nodes)
    pub n: usize,
    /// total length (cm); may change at control rate
    pub length: f64,
    pub area: Area,
    /// yielding wall parameters, or None for rigid
    pub wall: Option<WallParams>,
    /// cross-section perimeter relative to a circle of equal area (≥1)
    pub perimeter_factor: f64,
    /// multiplier on viscous resistance
    pub viscous_factor: f64,
    /// fraction of wall volume velocity radiated as sound (skin radiation)
    pub wall_radiation: f64,
}

impl TubeSpec {
    pub fn new(name: &str, n: usize, length: f64, area: Area) -> Self {
        TubeSpec { name: name.to_string(), n, length, area, wall: None, perimeter_factor: 1.0, viscous_factor: 1.0, wall_radiation: 0.0 }
    }
    pub fn wall(mut self, w: Option<WallParams>) -> Self {
        self.wall = w;
        self
    }
    pub fn perimeter(mut self, f: f64) -> Self {
        self.perimeter_factor = f;
        self
    }
    pub fn viscous(mut self, f: f64) -> Self {
        self.viscous_factor = f;
        self
    }
    pub fn radiating(mut self, f: f64) -> Self {
        self.wall_radiation = f;
        self
    }
}

/// A tube's place in the network (its nodes are `first..first + n`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tube {
    pub index: usize,
    pub n: usize,
    pub first: usize,
    /// index of the internal branch between node 0 and 1
    pub branch_base: usize,
}

impl Tube {
    #[inline]
    pub fn node(&self, i: usize) -> usize {
        self.first + i
    }
    #[inline]
    pub fn first_node(&self) -> usize {
        self.first
    }
    #[inline]
    pub fn last_node(&self) -> usize {
        self.first + self.n - 1
    }
    #[inline]
    pub fn branch(&self, i: usize) -> usize {
        self.branch_base + i
    }
}

const KIND_SERIES: u8 = 0; // inertance from adjacent half-sections
const KIND_PORT: u8 = 1; // own duct (area, length) in series with adjacent half-sections

/// Series load on a port in addition to its duct's mass and friction.
/// The entrance coefficient refers to the speed at the port itself.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct PortLoad {
    pub inertance: f64,
    pub resistance: f64,
    pub entrance: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct PortSpec {
    /// duct area (cm²)
    pub area: f64,
    /// duct length (cm)
    pub length: f64,
    /// kinetic loss coefficient for flow entering the duct (contraction)
    pub k_entrance: f64,
    /// kinetic loss coefficient for flow leaving the duct (jet expansion)
    pub k_exit: f64,
    /// slit-viscous width factor: if >0, viscous R = 12μ·len·w²/A³ (glottis-like slit of length w)
    pub slit_width: f64,
    /// include the adjacent half-section inertances
    pub include_half_sections: bool,
    /// additional constant series resistance (CGS acoustic ohms)
    pub extra_resistance: f64,
}

impl PortSpec {
    pub fn new(area: f64, length: f64) -> Self {
        PortSpec { area, length, k_entrance: 0.4, k_exit: 1.0, slit_width: 0.0, include_half_sections: true, extra_resistance: 0.0 }
    }
    pub fn kinetic(mut self, k_entrance: f64, k_exit: f64) -> Self {
        self.k_entrance = k_entrance;
        self.k_exit = k_exit;
        self
    }
    pub fn slit(mut self, w: f64) -> Self {
        self.slit_width = w;
        self
    }
    pub fn no_half_sections(mut self) -> Self {
        self.include_half_sections = false;
        self
    }
    pub fn resistance(mut self, r: f64) -> Self {
        self.extra_resistance = r;
        self
    }
}

// A series branch never has a PortSpec. Reuse that space for its transient
// coefficients, keeping the construction data for ports intact across finalize.
#[derive(Clone, Copy, Debug)]
enum BranchData {
    Port(PortSpec),
    Moving,
    Fixed([f64; 5]), // L, L/dt + R + Rh, Rh, K forward, K backward
}

const _: () = assert!(size_of::<BranchData>() <= size_of::<Option<PortSpec>>());

#[derive(Clone, Copy, PartialEq)]
enum Pass {
    Direct,
    Fill,
    Reuse,
}

// Runs belong to one render call, not to the network. Even direct edits
// to public geometry between renders are visible on the first sample.
pub(crate) struct GeometryRun {
    pass: Pass,
    nodes: std::ops::Range<usize>,
}

/// Linearised element values for frequency-domain analysis.
#[derive(Clone, Debug)]
pub struct LinearElements {
    pub n_nodes: usize,
    pub n_branches: usize,
    pub a: Vec<usize>,
    pub b: Vec<usize>,
    pub l: Vec<f64>,
    pub r: Vec<f64>,
    /// the high-frequency loss resistance of each series branch (0 when off; see
    /// [`AirwayNetwork::set_hf_loss`]), in parallel with an inductor `r_hf·hf_tau`
    pub r_hf: Vec<f64>,
    /// the loss's time constant (s), 1/(2π·corner)
    pub hf_tau: f64,
    pub open: Vec<bool>,
    pub c: Vec<f64>,
    pub wall_area: Vec<f64>,
    pub wall_m: Vec<f64>,
    pub wall_r: Vec<f64>,
    pub wall_k: Vec<f64>,
    pub wall_rad: Vec<f64>,
    pub fixed: Vec<bool>,
    pub rad_nodes: Vec<usize>,
    pub rad_area: Vec<f64>,
}

/// The high-frequency loss's default corner (Hz; see [`AirwayNetwork::set_hf_loss`]).
pub const HF_CORNER_HZ: f64 = 3000.0;
/// The share of the stability headroom the high-frequency loss may use (see
/// `AirwayNetwork::hf_share_max`): half, a margin rather than a measured value.
pub const HF_MARGIN: f64 = 0.5;

/// Below this a state is nothing (the network's own silence is 1e-9): see `flush_tiny`.
pub const TINY: f64 = 1e-30;
#[inline]
pub fn tiny(x: &mut f64) {
    if x.abs() < TINY {
        *x = 0.0;
    }
}
/// A number too small to be held at full precision, which a processor computes with slowly.
#[inline]
pub fn is_denormal(x: f64) -> bool {
    x != 0.0 && x.abs() < f64::MIN_POSITIVE
}

/// A turbulence noise source request (control rate).
#[derive(Clone, Copy, Debug)]
pub struct NoiseSpec {
    /// branch whose Reynolds number drives the source
    pub src: usize,
    /// branch to inject into when flow is positive (a→b)
    pub fwd: usize,
    /// branch to inject into when flow is negative
    pub bwd: usize,
    pub gain: f64,
    pub lowpass_hz: f64,
    pub highpass_hz: f64,
}

impl NoiseSpec {
    pub fn new(src: usize, fwd: usize, bwd: usize, gain: f64) -> Self {
        NoiseSpec { src, fwd, bwd, gain, lowpass_hz: 7000.0, highpass_hz: 400.0 }
    }
    pub fn band(mut self, lowpass_hz: f64, highpass_hz: f64) -> Self {
        self.lowpass_hz = lowpass_hz;
        self.highpass_hz = highpass_hz;
        self
    }
}

#[derive(Clone, Copy, Debug)]
pub struct NoiseSource {
    pub src: usize,
    pub fwd: usize,
    pub bwd: usize,
    pub gain: f64,
    distant_wall: bool,
    // band-shaping filter state
    hp: f64,
    lp1: f64,
    lp2: f64,
    lp_coef: f64,
    hp_coef: f64,
    /// last amplitude (telemetry)
    pub level: f64,
}

#[derive(Clone, Debug)]
pub struct AirwayNetwork {
    pub fs: f64,
    pub t: f64,
    inv_t: f64,

    pub tubes: Vec<Tube>,
    pub tube_names: Vec<String>,
    /// current total length of each tube (cm)
    pub tube_length: Vec<f64>,
    tube_specs: Vec<TubeSpec>,
    finalized: bool,

    // --- nodes ---
    pub n_nodes: usize,
    pub p: Vec<f64>,
    /// current node area (cm²)
    pub area: Vec<f64>,
    area_target: Vec<f64>,
    area_step: Vec<f64>,
    /// current minimum (sub-section) area per node: drives kinetic losses and Reynolds numbers
    pub amin: Vec<f64>,
    amin_target: Vec<f64>,
    amin_step: Vec<f64>,
    /// nodes with ≥3 connections get a compliance floor for leapfrog stability
    is_junction: Vec<bool>,
    inv_lsum: Vec<f64>,
    /// per-sample reciprocal minimum area (jet losses)
    inv_amin: Vec<f64>,
    /// neighbour lists (CSR) for redistributing squeezed volume of nearly closed nodes
    nbr_start: Vec<usize>,
    nbr_list: Vec<usize>,
    /// Step / acoustic compliance for ordinary sections. Only geometry changes this.
    pressure_gain: Vec<f64>,
    /// band-limited moving-wall volume source (2-pole low-pass state per node)
    vol_src1: Vec<f64>,
    vol_src2: Vec<f64>,
    vol_lp_coef: f64,
    /// cut-off of the moving-wall volume source (Hz): articulator-driven flow is sub-audio
    pub volume_source_hz: f64,
    /// below this node area (cm²) displaced volume is pushed into the neighbours
    pub squeeze_area: f64,
    /// model switches (diagnostics / ablation)
    pub enable_volume_source: bool,
    pub enable_junction_floor: bool,
    pub energy_safe: bool,
    /// diagnostics: use the larger kinetic coefficient for both flow directions
    pub symmetric_kinetic: bool,
    /// current section length (cm)
    pub dx: Vec<f64>,
    dx_target: Vec<f64>,
    dx_step: Vec<f64>,
    vol: Vec<f64>,
    inv_a: Vec<f64>,
    /// per-sample half-section terms of each node, shared by its branches (same operations, in
    /// the same order, as computing them per branch): Δ/A, and S·Δ·√A/A²·visc factor
    half_l: Vec<f64>,
    half_r: Vec<f64>,
    /// per branch: the high-frequency loss's inductor current (a low-pass of the branch flow) and
    /// the loss resistance it was last stepped with (see [`AirwayNetwork::set_hf_loss`])
    hf_lp: Vec<f64>,
    hf_r_prev: Vec<f64>,
    /// Wall surface driving volume flow. Only the geometry sweep changes
    /// this factor. The wall velocity itself still advances on every step.
    wall_surface: Vec<f64>,
    flow_sum: Vec<f64>,
    /// external volume-velocity injection per node for the next step (cleared after use)
    pub ext_flow: Vec<f64>,
    fixed: Vec<bool>,
    wall_m: Vec<f64>,
    wall_r: Vec<f64>,
    wall_k: Vec<f64>,
    /// perimeter factor·2√π (multiply by √A·Δ for wall area)
    wall_perim: Vec<f64>,
    wall_rad: Vec<f64>,
    has_wall: Vec<bool>,
    pub wall_y: Vec<f64>,
    wall_v: Vec<f64>,
    /// per-node wall volume velocity (telemetry)
    pub wall_u: Vec<f64>,
    node_tube: Vec<usize>,
    visc_f: Vec<f64>,
    rad_of: Vec<i32>,

    // --- branches ---
    pub n_branches: usize,
    b_a: Vec<usize>,
    b_b: Vec<usize>,
    b_kind: Vec<u8>,
    branch_data: Vec<BranchData>,
    pub u: Vec<f64>,
    mom: Vec<f64>,
    l_prev: Vec<f64>,
    /// extra series pressure sources (noise, driven sources), cleared each sample
    pub psrc: Vec<f64>,
    /// port branch area (cm²), current
    pub port_area: Vec<f64>,
    port_area_target: Vec<f64>,
    port_area_step: Vec<f64>,
    port_len: Vec<f64>,
    port_load: Vec<PortLoad>,
    port_kex: Vec<f64>,
    port_slit: Vec<f64>,
    /// Branch whose jet uses the hydraulic diameter of a slit.
    slit_jet: Option<usize>,
    port_half: Vec<bool>,
    /// branch "effective" area used for telemetry and Reynolds numbers
    pub branch_area: Vec<f64>,

    // --- radiation ---
    rad_nodes: Vec<usize>,
    rad_ul: Vec<f64>,
    rad_l_prev: Vec<f64>,
    /// radiated volume velocity of each radiator (telemetry)
    pub rad_u: Vec<f64>,
    rad_prev_total: f64,

    // --- sources/boundaries ---
    noise: Vec<NoiseSource>,
    noise_next: Vec<NoiseSource>,
    rng: Rng,
    // voiced glottal-jet vortex turbulence (0 gain when `VoiceSource::natural` == 0)
    vt_src: usize,
    vt_fwd: usize,
    vt_bwd: usize,
    vt_gain: f64,
    vt_gain_sm: f64,
    vt_gain_coef: f64,
    vt_rng: Rng,
    vt_hp1: f64,
    vt_lp1: f64,
    vt_lp2: f64,
    vt_hp_coef: f64,
    vt_lp1_coef: f64,
    vt_lp2_coef: f64,
    vt_env: f64,
    vt_env_coef: f64,
    pending_fixed: Vec<usize>,
    /// closure threshold (cm²): below this a branch passes no flow
    pub closed_area: f64,
    /// node area floor for volume/compliance (cm²)
    pub min_node_area: f64,
    /// global viscous loss scale
    pub viscous_scale: f64,
    /// reference angular frequency for frequency-independent viscous loss
    pub viscous_omega: f64,
    /// scale on turbulence noise gain
    pub noise_scale: f64,
    /// the high-frequency loss: its multiple of each series branch's viscous resistance (0 = off),
    /// corner (Hz), time constant (s), the inductor current's low-pass coefficient, and the
    /// stability cap's factor `HF_MARGIN/(1 − T/(2τ))`; set by [`AirwayNetwork::set_hf_loss`]
    hf_loss: f64,
    hf_corner_hz: f64,
    hf_tau: f64,
    hf_k: f64,
    hf_cap: f64,
    /// last output sample (radiated pressure derivative)
    pub out: f64,
}

/// The glottal area (cm²) the voiced jet's gain is set at.
const VT_AREA: f64 = 0.04;

impl AirwayNetwork {
    pub fn new(fs: f64) -> Self {
        Self::with_take(fs, 0)
    }

    pub(crate) fn with_take(fs: f64, take: u32) -> Self {
        let mut net = AirwayNetwork {
            fs,
            t: 1.0 / fs,
            inv_t: fs,
            tubes: Vec::new(),
            tube_names: Vec::new(),
            tube_length: Vec::new(),
            tube_specs: Vec::new(),
            finalized: false,
            n_nodes: 0,
            p: Vec::new(),
            area: Vec::new(),
            area_target: Vec::new(),
            area_step: Vec::new(),
            amin: Vec::new(),
            amin_target: Vec::new(),
            amin_step: Vec::new(),
            is_junction: Vec::new(),
            inv_lsum: Vec::new(),
            inv_amin: Vec::new(),
            nbr_start: Vec::new(),
            nbr_list: Vec::new(),
            pressure_gain: Vec::new(),
            vol_src1: Vec::new(),
            vol_src2: Vec::new(),
            vol_lp_coef: 0.0,
            volume_source_hz: 60.0,
            squeeze_area: 0.12,
            enable_volume_source: true,
            enable_junction_floor: true,
            energy_safe: true,
            symmetric_kinetic: false,
            dx: Vec::new(),
            dx_target: Vec::new(),
            dx_step: Vec::new(),
            vol: Vec::new(),
            inv_a: Vec::new(),
            half_l: Vec::new(),
            half_r: Vec::new(),
            hf_lp: Vec::new(),
            hf_r_prev: Vec::new(),
            wall_surface: Vec::new(),
            flow_sum: Vec::new(),
            ext_flow: Vec::new(),
            fixed: Vec::new(),
            wall_m: Vec::new(),
            wall_r: Vec::new(),
            wall_k: Vec::new(),
            wall_perim: Vec::new(),
            wall_rad: Vec::new(),
            has_wall: Vec::new(),
            wall_y: Vec::new(),
            wall_v: Vec::new(),
            wall_u: Vec::new(),
            node_tube: Vec::new(),
            visc_f: Vec::new(),
            rad_of: Vec::new(),
            n_branches: 0,
            b_a: Vec::new(),
            b_b: Vec::new(),
            b_kind: Vec::new(),
            branch_data: Vec::new(),
            u: Vec::new(),
            mom: Vec::new(),
            l_prev: Vec::new(),
            psrc: Vec::new(),
            port_area: Vec::new(),
            port_area_target: Vec::new(),
            port_area_step: Vec::new(),
            port_len: Vec::new(),
            port_load: Vec::new(),
            port_kex: Vec::new(),
            port_slit: Vec::new(),
            slit_jet: None,
            port_half: Vec::new(),
            branch_area: Vec::new(),
            rad_nodes: Vec::new(),
            rad_ul: Vec::new(),
            rad_l_prev: Vec::new(),
            rad_u: Vec::new(),
            rad_prev_total: 0.0,
            noise: Vec::with_capacity(16),
            noise_next: Vec::with_capacity(16),
            rng: Rng::new(crate::math::take_seed(12345, take)),
            vt_src: 0,
            vt_fwd: 0,
            vt_bwd: 0,
            vt_gain: 0.0,
            vt_gain_sm: 0.0,
            vt_gain_coef: 1.0 - exp(-1.0 / (0.004 * fs)),
            vt_rng: Rng::new(crate::math::take_seed(31337, take)),
            vt_hp1: 0.0,
            vt_lp1: 0.0,
            vt_lp2: 0.0,
            // Strouhal jet-impingement dipole spectrum: HP 900 Hz keeps F0/F1 clean; LP1 2200 Hz
            // gives the physical -6 dB/oct dipole rolloff (cancelling +6 dB/oct lip radiation so
            // radiated air is flat across 2-5 kHz); LP2 4800 Hz tames 5-10 kHz hiss.
            vt_hp_coef: exp((-2.0 * PI * 1500.0) / fs),
            vt_lp1_coef: 1.0 - exp((-2.0 * PI * js_min(5000.0, 0.25 * fs)) / fs),
            vt_lp2_coef: 1.0 - exp((-2.0 * PI * js_min(12000.0, 0.35 * fs)) / fs),
            vt_env: 0.0,
            vt_env_coef: 1.0 - exp(-1.0 / (0.0010 * fs)),
            pending_fixed: Vec::new(),
            closed_area: 2e-4,
            min_node_area: 0.02,
            viscous_scale: 1.0,
            viscous_omega: 2.0 * PI * 700.0,
            noise_scale: 1.0,
            hf_loss: 0.0,
            hf_corner_hz: HF_CORNER_HZ,
            hf_tau: 0.0,
            hf_k: 0.0,
            hf_cap: 0.0,
            out: 0.0,
        };
        net.set_hf_loss(0.0, HF_CORNER_HZ);
        net
    }

    /// A series loss that grows with frequency, on every series branch (ports keep their own):
    /// a resistor `R_h = multiple × r` (`r` the branch's viscous resistance) in parallel with an
    /// inductor `R_h·τ`, `τ = 1/(2π·corner_hz)`, in series with the branch. Its resistance is
    /// `R_h·(ωτ)²/(1 + (ωτ)²)`: nothing well below the corner, `R_h` well above. The inductor is
    /// taken out of the branch's own inertance, so below the corner the inertance, and with it F1
    /// and F2, stays where it was.
    ///
    /// Why: the viscous resistance is evaluated at one frequency (`viscous_omega`, 700 Hz) and there
    /// is no heat-conduction loss at all, while both boundary-layer losses grow as √f (Flanagan 1972,
    /// *Speech Analysis, Synthesis and Perception*, ch. 3). So the upper formants rang far too
    /// long: with the glottis closed the model's third formant of /u/ and /o/ had 12-14 Hz of
    /// bandwidth and the peaks near 4.1 kHz 20-40 Hz, where measured closed-glottis bandwidths
    /// (Fujimura & Lindqvist 1971, JASA 49:541; the regression of Hawks & Miller 1995, JASA
    /// 97:1343) are about 75 Hz at 2.3 kHz and 230 Hz at 4 kHz. The human voice's multiple 12 with
    /// a 3 kHz corner (`VoiceSource::softness` 1) was fitted to those bandwidths and chosen by ear;
    /// it is more than the √f law alone gives (about 2.6-3.5× the 700 Hz resistance at 2-4 kHz).
    ///
    /// `multiple` 0 (the default) is off, and the network computes exactly what it did without it.
    /// Called at control rate; computes no transcendental per sample.
    pub fn set_hf_loss(&mut self, multiple: f64, corner_hz: f64) {
        let multiple = js_max(0.0, multiple);
        if multiple == 0.0 && self.hf_loss != 0.0 {
            // off: the next time it comes on it starts from rest
            self.hf_lp.fill(0.0);
            self.hf_r_prev.fill(0.0);
        }
        self.hf_loss = multiple;
        self.hf_corner_hz = corner_hz;
        self.hf_tau = 1.0 / (2.0 * PI * corner_hz);
        self.hf_k = 1.0 - exp(-self.t / self.hf_tau);
        let den = 1.0 - 0.5 * self.t / self.hf_tau;
        // at T/(2τ) ≥ 1 taking inertance out never costs stability: only the 0.5 clamp is left
        self.hf_cap = if den > 0.0 { HF_MARGIN / den } else { f64::MAX };
    }

    /// The high-frequency loss's multiple and corner (Hz) (see [`AirwayNetwork::set_hf_loss`]).
    pub fn hf_loss(&self) -> (f64, f64) {
        (self.hf_loss, self.hf_corner_hz)
    }

    /// The share of a series branch's inertance `l0` the high-frequency loss may take (see
    /// [`AirwayNetwork::set_hf_loss`]). Taking `R_h·τ` out of the inertance raises the wave speed
    /// above the corner, and the sections are sized at up to 0.93 of the Courant limit, so a fixed
    /// cap of half the inertance blew up (female body, multiple 20, 96 kHz: a burst 26 dB over the
    /// envelope; tests/soft_voice.rs). With the resistance semi-implicit the leapfrog step is stable
    /// while `Ω0² < 4 − f·(4 − 2T/τ)`, `f = R_h·τ/l0` the share removed and `Ω0²/4 = s_loc` the
    /// branch's local Courant number squared, `T²·ρc²/(2·l0)·(1/V_a + 1/V_b)`. So
    /// `f ≤ (1 − s_loc)/(1 − T/(2τ))`; this keeps [`HF_MARGIN`] of that headroom, and never more
    /// than half the inertance.
    #[inline]
    fn hf_share_max(cap: f64, t2_rho_c2_half: f64, l0: f64, vol_a: f64, vol_b: f64) -> f64 {
        let s_loc = (t2_rho_c2_half / l0) * (1.0 / vol_a + 1.0 / vol_b);
        let head = cap * (1.0 - s_loc);
        if head > 0.0 {
            if head < 0.5 { head } else { 0.5 }
        } else {
            0.0
        }
    }

    pub fn add_tube(&mut self, spec: TubeSpec) -> Tube {
        assert!(!self.finalized, "network finalized");
        let t = Tube { index: self.tubes.len(), n: spec.n, first: self.n_nodes, branch_base: self.b_a.len() };
        self.tubes.push(t);
        self.tube_names.push(spec.name.clone());
        self.tube_length.push(spec.length);
        self.n_nodes += spec.n;
        // internal branches
        for i in 0..spec.n.saturating_sub(1) {
            self.push_branch(t.node(i), t.node(i + 1), KIND_SERIES, None);
        }
        self.tube_specs.push(spec);
        t
    }

    /// Connect two nodes with series half-section inertance (e.g. tube end to tube end).
    pub fn connect(&mut self, a: usize, b: usize) -> usize {
        self.push_branch(a, b, KIND_SERIES, None)
    }

    /// Connect two nodes through a duct with its own (time-varying) area: glottis, velum port, valves, necks.
    pub fn add_port(&mut self, a: usize, b: usize, spec: PortSpec) -> usize {
        self.push_branch(a, b, KIND_PORT, Some(spec))
    }

    /// Add a lumped cavity node (Helmholtz resonator volume) — returns node index.
    pub fn add_cavity(&mut self, name: &str, volume: f64, wall: Option<WallParams>) -> usize {
        // cavity = 1-node tube with area·length = volume (use a cube-ish proportion)
        let len = cbrt(volume);
        let t = self.add_tube(TubeSpec::new(name, 1, len, Area::Uniform(volume / len)).wall(wall).perimeter(1.2));
        t.first_node()
    }

    /// Prescribed-pressure boundary node (lungs, air sacs). Returns node index.
    pub fn add_pressure_node(&mut self, name: &str) -> usize {
        let t = self.add_tube(TubeSpec::new(name, 1, 1.0, Area::Uniform(100.0)));
        self.pending_fixed.push(t.first_node());
        t.first_node()
    }

    /// Attach a radiation load at an open end node. Returns radiator index.
    pub fn add_radiation(&mut self, node: usize) -> usize {
        self.rad_nodes.push(node);
        self.rad_nodes.len() - 1
    }

    fn push_branch(&mut self, a: usize, b: usize, kind: u8, spec: Option<PortSpec>) -> usize {
        self.b_a.push(a);
        self.b_b.push(b);
        self.b_kind.push(kind);
        self.branch_data.push(spec.map_or(BranchData::Moving, BranchData::Port));
        self.b_a.len() - 1
    }

    pub fn finalize(&mut self) {
        if self.finalized {
            return;
        }
        self.finalized = true;
        let n = self.n_nodes;
        let b = self.b_a.len();
        self.n_branches = b;
        let zf = |len: usize| vec![0.0f64; len];
        self.p = zf(n);
        self.area = zf(n);
        self.area_target = zf(n);
        self.area_step = zf(n);
        self.amin = zf(n);
        self.amin_target = zf(n);
        self.amin_step = zf(n);
        self.is_junction = vec![false; n];
        self.inv_lsum = zf(n);
        self.inv_amin = zf(n);
        self.dx = zf(n);
        self.dx_target = zf(n);
        self.dx_step = zf(n);
        self.vol = zf(n);
        self.inv_a = zf(n);
        self.half_l = zf(n);
        self.half_r = zf(n);
        self.wall_surface = zf(n);
        self.flow_sum = zf(n);
        self.ext_flow = zf(n);
        self.fixed = vec![false; n];
        self.wall_m = zf(n);
        self.wall_r = zf(n);
        self.wall_k = zf(n);
        self.wall_perim = zf(n);
        self.wall_rad = zf(n);
        self.has_wall = vec![false; n];
        self.wall_y = zf(n);
        self.wall_v = zf(n);
        self.wall_u = zf(n);
        self.node_tube = vec![0; n];
        self.visc_f = zf(n);
        self.rad_of = vec![-1; n];
        for ti in 0..self.tubes.len() {
            let t = self.tubes[ti];
            let spec = &self.tube_specs[ti];
            let dx = spec.length / spec.n as f64;
            for i in 0..t.n {
                let k = t.node(i);
                let a = match &spec.area {
                    Area::Uniform(a) => *a,
                    Area::Profile(v) => v[i],
                };
                self.area[k] = a;
                self.area_target[k] = a;
                self.amin[k] = a;
                self.amin_target[k] = a;
                self.dx[k] = dx;
                self.dx_target[k] = dx;
                self.node_tube[k] = t.index;
                self.visc_f[k] = spec.viscous_factor;
                if let Some(w) = spec.wall {
                    self.has_wall[k] = true;
                    self.wall_m[k] = w.mass;
                    self.wall_r[k] = w.resistance;
                    self.wall_k[k] = w.stiffness;
                }
                self.wall_perim[k] = spec.perimeter_factor * 2.0 * sqrt(PI);
                self.wall_rad[k] = spec.wall_radiation;
            }
        }
        for &k in &self.pending_fixed {
            self.fixed[k] = true;
        }
        self.u = zf(b);
        self.mom = zf(b);
        self.hf_lp = zf(b);
        self.hf_r_prev = zf(b);
        self.l_prev = zf(b);
        let mut degree = vec![0usize; n];
        for j in 0..b {
            degree[self.b_a[j]] += 1;
            degree[self.b_b[j]] += 1;
        }
        for k in 0..n {
            self.is_junction[k] = degree[k] >= 3;
        }
        self.nbr_start = vec![0; n + 1];
        for k in 0..n {
            self.nbr_start[k + 1] = self.nbr_start[k] + degree[k];
        }
        self.nbr_list = vec![0; self.nbr_start[n]];
        let mut fill_n: Vec<usize> = self.nbr_start[..n].to_vec();
        for j in 0..b {
            let (a, bb) = (self.b_a[j], self.b_b[j]);
            self.nbr_list[fill_n[a]] = bb;
            fill_n[a] += 1;
            self.nbr_list[fill_n[bb]] = a;
            fill_n[bb] += 1;
        }
        self.pressure_gain = zf(n);
        self.vol_src1 = zf(n);
        self.vol_src2 = zf(n);
        self.vol_lp_coef = 1.0 - exp((-2.0 * PI * self.volume_source_hz) / self.fs);
        self.psrc = zf(b);
        self.port_area = zf(b);
        self.port_area_target = zf(b);
        self.port_area_step = zf(b);
        self.port_len = zf(b);
        self.port_load = vec![PortLoad::default(); b];
        self.port_kex = zf(b);
        self.port_slit = zf(b);
        self.port_half = vec![false; b];
        self.branch_area = zf(b);
        for j in 0..b {
            if let BranchData::Port(s) = self.branch_data[j] {
                self.port_area[j] = s.area;
                self.port_area_target[j] = s.area;
                self.port_len[j] = s.length;
                self.port_load[j].entrance = s.k_entrance;
                self.port_kex[j] = s.k_exit;
                self.port_slit[j] = s.slit_width;
                self.port_half[j] = s.include_half_sections;
                self.port_load[j].resistance = s.extra_resistance;
            }
        }
        let nr = self.rad_nodes.len();
        self.rad_ul = zf(nr);
        self.rad_l_prev = zf(nr);
        self.rad_u = zf(nr);
        for r in 0..nr {
            self.rad_of[self.rad_nodes[r]] = r as i32;
        }
        for k in 0..n {
            let a = js_max(self.area[k], self.min_node_area);
            self.vol[k] = a * self.dx[k];
            self.inv_a[k] = 1.0 / js_max(self.area[k], 1e-6);
        }
        self.check_cfl();
    }

    /// Courant number of the shortest non-fixed section (informational).
    pub fn check_cfl(&self) -> f64 {
        let mut min_dx = f64::INFINITY;
        for k in 0..self.n_nodes {
            if !self.fixed[k] {
                min_dx = js_min(min_dx, self.dx_target[k]);
            }
        }
        (C_SOUND * self.t) / min_dx
    }

    // ---------------------------------------------------------------- control-rate API

    /// Set target areas (and optionally total length) of a tube, reached at the end of the next block.
    pub fn set_tube_targets(&mut self, t: Tube, areas: &[f64], length: Option<f64>, min_areas: Option<&[f64]>) {
        for i in 0..t.n {
            let a = js_max(0.0, areas[i]);
            self.area_target[t.node(i)] = a;
            self.amin_target[t.node(i)] = match min_areas {
                Some(m) => js_max(0.0, js_min(a, m[i])),
                None => a,
            };
        }
        if let Some(length) = length {
            self.tube_length[t.index] = length;
            let d = length / t.n as f64;
            for i in 0..t.n {
                self.dx_target[t.node(i)] = d;
            }
        }
    }

    pub fn set_node_area_target(&mut self, node: usize, area: f64) {
        self.area_target[node] = js_max(0.0, area);
        self.amin_target[node] = self.area_target[node];
    }

    pub fn set_port_target(&mut self, branch: usize, area: f64) {
        self.port_area_target[branch] = js_max(0.0, area);
    }

    /// Unlike tube sections, ports are solved anew each step.
    #[inline]
    pub(crate) fn set_port_load(&mut self, branch: usize, load: PortLoad) {
        self.port_load[branch] = load;
    }

    /// Long dimension of a slit in cm (the viscous loss scales with its square).
    pub(crate) fn set_glottal_slit(&mut self, branch: usize, width: f64, hydraulic: bool) {
        self.port_slit[branch] = width;
        self.slit_jet = hydraulic.then_some(branch);
    }

    /// Immediately set a port area (per-sample sources such as the glottis call this every sample).
    #[inline]
    pub fn set_port_area(&mut self, branch: usize, area: f64) {
        self.port_area[branch] = if area < 0.0 { 0.0 } else { area };
        self.port_area_target[branch] = self.port_area[branch];
        self.port_area_step[branch] = 0.0;
    }

    #[inline]
    pub fn set_fixed_pressure(&mut self, node: usize, p: f64) {
        self.p[node] = p;
    }

    /// Jump the geometry to the current targets immediately (initialisation; no dV/dt transient).
    pub fn snap_to_targets(&mut self) {
        for k in 0..self.n_nodes {
            self.area[k] = self.area_target[k];
            self.amin[k] = self.amin_target[k];
            self.dx[k] = self.dx_target[k];
            self.vol[k] = js_max(self.area[k], self.min_node_area) * self.dx[k];
            self.inv_a[k] = 1.0 / js_max(self.area[k], 1e-6);
            self.area_step[k] = 0.0;
            self.amin_step[k] = 0.0;
            self.dx_step[k] = 0.0;
        }
        for j in 0..self.n_branches {
            if self.b_kind[j] == KIND_PORT {
                self.port_area[j] = self.port_area_target[j];
                self.port_area_step[j] = 0.0;
            }
        }
    }

    /// Prepare per-sample linear ramps toward the targets over `samples` internal samples.
    pub fn begin_block(&mut self, samples: usize) {
        let inv = 1.0 / js_max(1.0, samples as f64);
        let mut max_p = 0.0;
        for k in 0..self.n_nodes {
            self.area_step[k] = (self.area_target[k] - self.area[k]) * inv;
            self.amin_step[k] = (self.amin_target[k] - self.amin[k]) * inv;
            self.dx_step[k] = (self.dx_target[k] - self.dx[k]) * inv;
            if !self.fixed[k] {
                let ap = self.p[k].abs();
                if ap > max_p {
                    max_p = ap;
                }
            }
        }
        // flush decayed state to zero (avoids denormal slowdowns in silent tails)
        if max_p < 1e-9 {
            let mut max_u = 0.0;
            for j in 0..self.n_branches {
                max_u = js_max(max_u, self.u[j].abs());
            }
            if max_u < 1e-9 {
                self.flush_state();
            }
        }
        for j in 0..self.n_branches {
            if self.b_kind[j] == KIND_PORT {
                self.port_area_step[j] = (self.port_area_target[j] - self.port_area[j]) * inv;
            }
        }
        self.flush_tiny();
    }

    /// How many of the states `flush_tiny` looks after are denormal (for tests: none should be).
    pub fn denormal_states(&self) -> usize {
        let per_node = [&self.p, &self.wall_v, &self.wall_y, &self.vol_src1, &self.vol_src2];
        let per_branch = [&self.u, &self.mom, &self.hf_lp, &self.rad_ul, &self.rad_u];
        let arrays = per_node.iter().chain(per_branch.iter()).map(|a| a.iter().filter(|x| is_denormal(**x)).count()).sum::<usize>();
        let noise = self.noise.iter().map(|s| [s.hp, s.lp1, s.lp2, s.level].iter().filter(|x| is_denormal(**x)).count()).sum::<usize>();
        let vt = [self.vt_gain_sm, self.vt_hp1, self.vt_lp1, self.vt_lp2, self.vt_env].iter().filter(|x| is_denormal(**x)).count();
        arrays + noise + vt + is_denormal(self.rad_prev_total) as usize
    }

    /// Zero whatever has decayed to nothing, each on its own. The flush above waits for the whole
    /// network to fall silent, but one part can die away while another sounds: a nasal tract shut
    /// off by the velum, a sealed cell, the wall-movement source once the mouth has stopped moving.
    /// Their states then shrink into the denormal range and stay there (a one-pole decay rounds a
    /// small enough denormal back to itself), and arithmetic on denormals is several times slower:
    /// measured, a block took four times as long after the velum had been lowered and raised.
    /// WebAssembly has no flush-to-zero mode, so it is done here, once a control block.
    fn flush_tiny(&mut self) {
        for k in 0..self.n_nodes {
            if !self.fixed[k] {
                tiny(&mut self.p[k]);
            }
            tiny(&mut self.wall_v[k]);
            tiny(&mut self.wall_y[k]);
            tiny(&mut self.vol_src1[k]);
            tiny(&mut self.vol_src2[k]);
        }
        for j in 0..self.n_branches {
            tiny(&mut self.u[j]);
            tiny(&mut self.mom[j]);
            // the high-frequency loss's state decays with the branch's flow: it goes denormal with it
            tiny(&mut self.hf_lp[j]);
        }
        for r in 0..self.rad_ul.len() {
            tiny(&mut self.rad_ul[r]);
            tiny(&mut self.rad_u[r]);
        }
        tiny(&mut self.rad_prev_total);
        for s in self.noise.iter_mut() {
            tiny(&mut s.hp);
            tiny(&mut s.lp1);
            tiny(&mut s.lp2);
            tiny(&mut s.level);
        }
        tiny(&mut self.vt_gain_sm);
        tiny(&mut self.vt_hp1);
        tiny(&mut self.vt_lp1);
        tiny(&mut self.vt_lp2);
        tiny(&mut self.vt_env);
    }

    /// Give a walled tube other tissue, and the share of its movement heard through the skin.
    pub fn set_wall(&mut self, t: Tube, w: WallParams, radiation: f64) {
        for i in 0..t.n {
            let k = t.node(i);
            self.wall_m[k] = w.mass;
            self.wall_r[k] = w.resistance;
            self.wall_k[k] = w.stiffness;
            self.wall_rad[k] = radiation;
        }
    }

    /// Set the voiced glottal-jet vortex turbulence dipole (control rate; 0 = off).
    /// Separate from the steady-jet `Re²` aspiration source so voiced phonation carries realistic
    /// broadband epilaryngeal turbulence (1.5-12 kHz, smooth cycle-synchronous modulation) without
    /// boosting voiceless abducted stops (/k/, /t/, /h/).
    pub fn set_voiced_turbulence(&mut self, src: usize, fwd: usize, bwd: usize, gain: f64) {
        self.vt_src = src;
        self.vt_fwd = fwd;
        self.vt_bwd = bwd;
        self.vt_gain = js_max(0.0, gain);
    }

    /// Replace the set of turbulence noise sources (called at control rate). Filter states of
    /// sources whose (src, fwd) pair persists are kept, to avoid clicks.
    pub fn set_noise_sources(&mut self, list: &[NoiseSpec]) {
        self.set_noise_sources_with_wall(list, None);
    }

    pub(crate) fn set_noise_sources_with_wall(&mut self, list: &[NoiseSpec], wall: Option<usize>) {
        self.noise_next.clear();
        for (index, s) in list.iter().enumerate() {
            let prev = self.noise.iter().find(|o| o.src == s.src && o.fwd == s.fwd);
            self.noise_next.push(NoiseSource {
                src: s.src,
                fwd: s.fwd,
                bwd: s.bwd,
                gain: s.gain,
                distant_wall: wall == Some(index) && self.slit_jet.is_some(),
                hp: prev.map_or(0.0, |p| p.hp),
                lp1: prev.map_or(0.0, |p| p.lp1),
                lp2: prev.map_or(0.0, |p| p.lp2),
                lp_coef: 1.0 - exp((-2.0 * PI * s.lowpass_hz) / self.fs),
                hp_coef: exp((-2.0 * PI * s.highpass_hz) / self.fs),
                level: 0.0,
            });
        }
        core::mem::swap(&mut self.noise, &mut self.noise_next);
    }

    fn flush_state(&mut self) {
        for k in 0..self.n_nodes {
            if !self.fixed[k] {
                self.p[k] = 0.0;
            }
            self.wall_v[k] = 0.0;
            if self.wall_y[k].abs() < 1e-12 {
                self.wall_y[k] = 0.0;
            }
        }
        self.u.fill(0.0);
        self.mom.fill(0.0);
        self.hf_lp.fill(0.0);
        self.rad_ul.fill(0.0);
        self.vt_gain_sm = 0.0;
        self.vt_hp1 = 0.0;
        self.vt_lp1 = 0.0;
        self.vt_lp2 = 0.0;
        self.vt_env = 0.0;
    }

    pub fn noise_sources(&self) -> &[NoiseSource] {
        &self.noise
    }

    // ---------------------------------------------------------------- per-sample step

    /// Advance one internal sample. Returns radiated pressure (arbitrary units ∝ dU_rad/dt).
    pub fn step(&mut self) -> f64 {
        self.advance::<false>(&mut GeometryRun { pass: Pass::Direct, nodes: 0..self.n_nodes })
    }

    /// No external geometry, wall or loss edits until the run ends. Ordinary
    /// pressure, flow and port changes (including the glottis) are unrestricted.
    pub(crate) fn geometry_run(&self, frames: usize, steps: i64) -> GeometryRun {
        // For short spans setup costs more than the saved arithmetic.
        let pass = if frames >= 4 && steps >= 4 { Pass::Fill } else { Pass::Direct };
        GeometryRun { pass, nodes: 0..self.n_nodes }
    }

    pub(crate) fn step_in_run(&mut self, run: &mut GeometryRun) -> f64 {
        if run.pass == Pass::Direct {
            self.step()
        } else {
            self.advance::<true>(run)
        }
    }

    // Keep the direct path free of cache tests in its per-branch loop.
    // It also serves callers that send just one or two output frames.
    fn advance<const CACHE: bool>(&mut self, run: &mut GeometryRun) -> f64 {
        let pass = if CACHE { run.pass } else { Pass::Direct };
        let nodes = if CACHE { run.nodes.clone() } else { 0..self.n_nodes };
        let n = self.n_nodes;
        let nb = self.n_branches;
        let t = self.t;
        let inv_t = self.inv_t;
        let min_a = self.min_node_area;

        // 1) geometry ramps and the moving-wall volume source. The raw −dV/dt of each node is first
        //    split between the node and its open neighbours (a nearly closed cell cannot hold the air
        //    its walls displace), THEN each node's total injection is low-passed: dV/dt is piecewise
        //    constant across control blocks and the split switches as cells close, and the output is a
        //    derivative of flow, so unfiltered steps would radiate as clicks. Linear filtering after
        //    the split keeps mass conserved.
        let sq = self.squeeze_area;
        let vol_on = self.enable_volume_source;
        if vol_on {
            self.flow_sum.fill(0.0);
        }
        {
            // Give each sweep equally long checked slices: no per-node bounds checks
            // in its inner loop, even when the public vectors are resized by a caller.
            let (area, amin, dx) = (&mut self.area[..n], &mut self.amin[..n], &mut self.dx[..n]);
            let (area_step, amin_step, dx_step) = (&self.area_step[..n], &self.amin_step[..n], &self.dx_step[..n]);
            let vol = &mut self.vol[..n];
            // Reuse the flow buffer until the filtered injection is ready.
            let inj = &mut self.flow_sum[..n];
            // After the first sweep, a zero-increment cell is clamped,
            // has constant volume and produces no raw injection. Moving
            // neighbours may still spill into it, so filter all n below.
            assert!(nodes.end <= n);
            for k in nodes.clone() {
                let mut a = area[k] + area_step[k];
                if a < 0.0 {
                    a = 0.0;
                }
                area[k] = a;
                let mut am = amin[k] + amin_step[k];
                if am < 0.0 {
                    am = 0.0;
                }
                let amk = if am > a { a } else { am };
                amin[k] = amk;
                dx[k] += dx_step[k];
                let d = dx[k];
                let v = (if a > min_a { a } else { min_a }) * d;
                if vol_on {
                    let raw = -(v - vol[k]) * inv_t;
                    let ae = if amin[k] < a { amin[k] } else { a }; // a node sealed at its minimum cannot hold air either
                    if raw != 0.0 && ae < sq {
                        let tt = ae / sq;
                        let keep = tt * tt * (3.0 - 2.0 * tt);
                        inj[k] += raw * keep;
                        let sp = raw * (1.0 - keep);
                        let (s0, s1) = (self.nbr_start[k], self.nbr_start[k + 1]);
                        let mut n_open = 0usize;
                        for e in s0..s1 {
                            let m = self.nbr_list[e];
                            if js_min(area[m], amin[m]) >= sq || self.amin_target[m] >= sq {
                                n_open += 1;
                            }
                        }
                        if n_open > 0 {
                            let share = sp / n_open as f64;
                            for e in s0..s1 {
                                let m = self.nbr_list[e];
                                if js_min(area[m], amin[m]) >= sq || self.amin_target[m] >= sq {
                                    inj[m] += share;
                                }
                            }
                        } // else: fully sealed pocket, the squeezed air leaves laterally (absorbed)
                    } else {
                        inj[k] += raw;
                    }
                }
                vol[k] = v;
            }
            // Each squeeze must see the neighbours at its own point in the ramp. Only
            // the independent half-section calculations can run in parallel lanes.
            let (wall_perim, visc_f) = (&self.wall_perim[..n], &self.visc_f[..n]);
            let (inv_a, inv_amin) = (&mut self.inv_a[..n], &mut self.inv_amin[..n]);
            let (wall_surface, half_l, half_r) = (&mut self.wall_surface[..n], &mut self.half_l[..n], &mut self.half_r[..n]);
            let pressure_gain = &mut self.pressure_gain[..n];
            for k in nodes {
                pressure_gain[k] = t / (vol[k] / RHO_C2);
                let a = area[k];
                let d = dx[k];
                let ia = 1.0 / (if a > 1e-6 { a } else { 1e-6 });
                inv_a[k] = ia;
                inv_amin[k] = 1.0 / (if amin[k] > 1e-6 { amin[k] } else { 1e-6 });
                let sa = sqrt(a);
                // Keep the original order: the viscous term below groups d first.
                let wall_root = if a > min_a { sa } else { sqrt(min_a) };
                wall_surface[k] = wall_perim[k] * wall_root * d;
                half_l[k] = d * ia;
                half_r[k] = wall_perim[k] * d * sa * ia * ia * visc_f[k];
            }
            self.inv_lsum[..n].fill(0.0);
        }
        let ext_flow = &mut self.ext_flow[..n];
        if vol_on {
            let vol_src1 = &mut self.vol_src1[..n];
            let vol_src2 = &mut self.vol_src2[..n];
            let flow_sum = &mut self.flow_sum[..n];
            let c = self.vol_lp_coef;
            for k in 0..n {
                vol_src1[k] += c * (flow_sum[k] - vol_src1[k]);
                let s1 = vol_src1[k];
                vol_src2[k] += c * (s1 - vol_src2[k]);
                flow_sum[k] = ext_flow[k] + vol_src2[k];
            }
        } else {
            self.flow_sum[..n].copy_from_slice(ext_flow);
        }
        ext_flow.fill(0.0);

        // 2) turbulence noise → series pressure sources
        self.psrc.fill(0.0);
        if !self.noise.is_empty() || self.vt_gain > 0.0 || self.vt_gain_sm > 0.0 {
            self.compute_noise();
        }

        // 3) branches
        let visc = sqrt((RHO * MU * self.viscous_omega) / 2.0) * self.viscous_scale;
        let closed = self.closed_area;
        let half_rho = 0.5 * RHO;
        let enable_energy_safe = self.energy_safe;
        let symmetric = self.symmetric_kinetic;
        let hf_on = self.hf_loss > 0.0;
        let (hf_m, hf_tau, hf_k, hf_cap) = (self.hf_loss, self.hf_tau, self.hf_k, self.hf_cap);
        let t2_rho_c2_half = 0.5 * t * t * RHO_C2;
        {
            // the arrays the branch loop reads, borrowed once (checked indexing costs nothing
            // measurable here, against get_unchecked)
            let amin = &self.amin[..n];
            let inv_a = &self.inv_a[..n];
            let inv_amin = &self.inv_amin[..n];
            let half_l = &self.half_l[..n];
            let half_r = &self.half_r[..n];
            let is_j = &self.is_junction[..n];
            let p = &self.p[..n];
            let flow_sum = &mut self.flow_sum[..n];
            let inv_lsum = &mut self.inv_lsum[..n];
            let (b_a, b_b, b_kind) = (&self.b_a[..nb], &self.b_b[..nb], &self.b_kind[..nb]);
            let (u_arr, mom, l_prev, psrc) = (&mut self.u[..nb], &mut self.mom[..nb], &mut self.l_prev[..nb], &self.psrc[..nb]);
            let data = &mut self.branch_data[..nb];
            let stationary = |k: usize| self.area_step[k] == 0.0 && self.amin_step[k] == 0.0 && self.dx_step[k] == 0.0;
            if pass == Pass::Fill {
                // The trachea and nasal tubes usually lie outside the moving
                // region. Trim its ends once, leaving a contiguous sweep.
                let mut start = 0;
                let mut end = n;
                while start < end && stationary(start) {
                    start += 1;
                }
                while start < end && stationary(end - 1) {
                    end -= 1;
                }
                run.nodes = start..end;
                run.pass = Pass::Reuse;
            }
            let branch_area = &mut self.branch_area[..nb];
            let (hf_lp, hf_r_prev) = (&mut self.hf_lp[..nb], &mut self.hf_r_prev[..nb]);
            let vol = &self.vol[..n];
            let port_area = &mut self.port_area[..nb];
            let (port_area_step, port_len, port_half, port_slit, port_load, port_kex) = (&self.port_area_step[..nb], &self.port_len[..nb], &self.port_half[..nb], &self.port_slit[..nb], &self.port_load[..nb], &self.port_kex[..nb]);
            for j in 0..nb {
                let a = b_a[j];
                let b = b_b[j];
                let l: f64;
                let bq: f64;
                let mut kf: f64;
                let mut kb: f64;
                // the high-frequency loss's resistance on this branch (series branches, when on)
                let mut rh = 0.0;
                let series = b_kind[j] == KIND_SERIES;
                let cached;
                if pass == Pass::Reuse && let BranchData::Fixed(values) = data[j] {
                    [l, bq, rh, kf, kb] = values;
                    cached = true;
                } else if series {
                    cached = false;
                    let ma = amin[a];
                    let mb = amin[b];
                    let a_eff = if ma < mb { ma } else { mb };
                    // The geometry sweep clamps each minimum to its current
                    // area, so a closed cell also closes its minimum.
                    if a_eff < closed {
                        // A moving branch can reopen later in this same run.
                        if pass == Pass::Fill {
                            data[j] = BranchData::Moving;
                        }
                        u_arr[j] = 0.0;
                        mom[j] = 0.0;
                        // a closed branch holds no current in its loss either, and reopens from rest
                        hf_lp[j] = 0.0;
                        hf_r_prev[j] = 0.0;
                        branch_area[j] = a_eff;
                        continue;
                    }
                    branch_area[j] = a_eff;
                    let ia = inv_a[a];
                    let ib = inv_a[b];
                    let l0 = half_rho * (half_l[a] + half_l[b]);
                    // viscous: R = S·l/A² · sqrt(ρμω/2) with S = perimeter of each half-section
                    let r = 0.5 * visc * (half_r[a] + half_r[b]);
                    if hf_on {
                        // the loss's inductor rh·τ comes out of the branch's own inertance, within
                        // the stability cap (`hf_share_max`: reduce rh, never the low-frequency inertance)
                        rh = hf_m * r;
                        let f_max = Self::hf_share_max(hf_cap, t2_rho_c2_half, l0, vol[a], vol[b]);
                        if rh * hf_tau > f_max * l0 {
                            rh = f_max * l0 / hf_tau;
                        }
                        l = l0 - rh * hf_tau;
                    } else {
                        l = l0;
                    }
                    // Borda–Carnot: the jet leaving the narrowest point of the upstream node expands into
                    // the downstream node (sub-section minima make short constrictions lossy as they should be)
                    let ima = inv_amin[a];
                    let imb = inv_amin[b];
                    // A positive expansion in one direction is a contraction in the other.
                    // Keep 0.1 of the reverse expansion as the vena contracta loss.
                    let ef = (ima - ib).max(0.0);
                    let eb = (imb - ia).max(0.0);
                    kf = half_rho * ef * ef + 0.1 * half_rho * eb * eb;
                    kb = half_rho * eb * eb + 0.1 * half_rho * ef * ef;
                    let linear = l * inv_t + r;
                    bq = if hf_on { linear + rh } else { linear };
                    if pass == Pass::Fill {
                        data[j] = if stationary(a) && stationary(b) {
                            BranchData::Fixed([l, bq, rh, kf, kb])
                        } else {
                            BranchData::Moving
                        };
                    }
                } else {
                    cached = false;
                    port_area[j] += port_area_step[j];
                    let mut ap = port_area[j];
                    if ap < 0.0 {
                        port_area[j] = 0.0;
                        ap = 0.0;
                    }
                    branch_area[j] = ap;
                    if ap < closed {
                        u_arr[j] = 0.0;
                        mom[j] = 0.0;
                        continue;
                    }
                    let ip = 1.0 / ap;
                    let len = port_len[j];
                    let mut ll = RHO * len * ip;
                    if port_half[j] {
                        ll += half_rho * (half_l[a] + half_l[b]);
                    }
                    l = ll + port_load[j].inertance;
                    let w = port_slit[j];
                    let mut rr = if w > 0.0 { (12.0 * MU * len * w * w) * ip * ip * ip } else { visc * 2.0 * sqrt(PI) * len * sqrt(ap) * ip * ip };
                    rr += port_load[j].resistance;
                    bq = l * inv_t + rr;
                    // kinetic: entrance (contraction) + exit (jet expansion into the downstream node)
                    let ex_f = ip - inv_a[b]; // flow a→b exits into b
                    let ex_b = ip - inv_a[a]; // flow b→a exits into a
                    let kin = port_load[j].entrance * half_rho * ip * ip;
                    kf = kin + port_kex[j] * half_rho * (if ex_f > 0.0 { ex_f * ex_f } else { 0.0 });
                    kb = kin + port_kex[j] * half_rho * (if ex_b > 0.0 { ex_b * ex_b } else { 0.0 });
                }
                if symmetric {
                    let km = if kf > kb { kf } else { kb };
                    kf = km;
                    kb = km;
                }
                // Fill has already transferred momentum and flux at the
                // new L and Rh. Across the same run neither changes on a
                // fixed series branch, but pressure and currents still do.
                let mut m0 = mom[j];
                let hf_here = hf_on && series;
                if !cached {
                    // Closing (L↑) conserves momentum. On opening, conserve
                    // flow instead so the falling inertance cannot add energy.
                    if enable_energy_safe && l < l_prev[j] {
                        m0 = l * u_arr[j];
                    }
                    l_prev[j] = l;
                }
                if hf_here && !cached {
                    // The inductor rh·τ grows as a section narrows. Holding its current while it grows
                    // handed a closing gap energy (a sliding closure with trapped pressure spiked), so
                    // conserve its flux then, as the branch's own inertance does (`energy_safe`).
                    let rp = hf_r_prev[j];
                    if rh > rp {
                        hf_lp[j] *= rp / rh;
                    }
                    hf_r_prev[j] = rh;
                }
                let mut c = p[a] - p[b] + psrc[j] + m0 * inv_t;
                if hf_here {
                    // semi-implicit: the resistor carries u − (the inductor's current last step)
                    c += rh * hf_lp[j];
                }
                let k = if c >= 0.0 { kf } else { kb };
                let u = if k > 0.0 {
                    (2.0 * c) / (bq + sqrt(bq * bq + 4.0 * k * c.abs()))
                } else {
                    c / bq
                };
                u_arr[j] = u;
                if hf_here {
                    hf_lp[j] += hf_k * (u - hf_lp[j]);
                }
                mom[j] = l * u;
                flow_sum[a] -= u;
                flow_sum[b] += u;
                if is_j[a] | is_j[b] {
                    let il = 1.0 / l;
                    inv_lsum[a] += il;
                    inv_lsum[b] += il;
                }
            }
        }

        // 4) walls (velocity at half step from p(n), displacement integrates)
        let has_wall = &self.has_wall[..n];
        let (wall_m, wall_r, wall_k) = (&self.wall_m[..n], &self.wall_r[..n], &self.wall_k[..n]);
        let wall_rad = &self.wall_rad[..n];
        let (area, wall_surface) = (&self.area[..n], &self.wall_surface[..n]);
        let (wall_v, wall_y, wall_u) = (&mut self.wall_v[..n], &mut self.wall_y[..n], &mut self.wall_u[..n]);
        let flow_sum = &mut self.flow_sum[..n];
        let p = &mut self.p[..n];
        let mut wall_rad_sum = 0.0;
        for k in 0..n {
            if !has_wall[k] {
                continue;
            }
            let m = wall_m[k];
            let r = wall_r[k];
            let v = ((m * inv_t - 0.5 * r) * wall_v[k] + p[k] - wall_k[k] * wall_y[k]) / (m * inv_t + 0.5 * r);
            wall_v[k] = v;
            wall_y[k] += t * v;
            let uw = wall_surface[k] * v;
            wall_u[k] = uw;
            flow_sum[k] -= uw;
            wall_rad_sum += uw * wall_rad[k];
        }

        // 5) nodes (radiation loads handled semi-implicitly)
        let fixed = &self.fixed[..n];
        let amin = &self.amin[..n];
        let rad_of = &self.rad_of[..n];
        let vol = &self.vol[..n];
        let is_junction = &self.is_junction[..n];
        let inv_lsum = &self.inv_lsum[..n];
        let t2 = t * t;
        let pressure_gain = &self.pressure_gain[..n];
        let mut rad_total = wall_rad_sum;
        let cl = self.closed_area;
        for k in 0..n {
            if fixed[k] {
                continue;
            }
            // sealed if the cell itself, or its narrowest point, is closed (then all its series
            // branches are closed too, and compressing its remaining volume would trap pressure)
            if amin[k] < cl {
                let rr = rad_of[k];
                if rr >= 0 {
                    // sealed aperture: its outer face is the atmosphere, so it relaxes to 0 (tracking the
                    // pressurised cavity behind would discharge as a radiated spike on reopening)
                    p[k] *= 0.98;
                } else {
                    // sealed interior cell (tissue contact): no air of its own; follow open neighbours
                    let mut sum = 0.0;
                    let mut cnt = 0usize;
                    for e in self.nbr_start[k]..self.nbr_start[k + 1] {
                        let m = self.nbr_list[e];
                        if amin[m] >= cl {
                            sum += p[m];
                            cnt += 1;
                        }
                    }
                    if cnt > 0 {
                        p[k] += 0.02 * (sum / cnt as f64 - p[k]);
                    }
                }
                if rr >= 0 {
                    let rr = rr as usize;
                    // sealed aperture: let the radiated flow die away smoothly (no derivative step)
                    self.rad_ul[rr] *= 0.995;
                    self.rad_u[rr] = self.rad_ul[rr];
                    rad_total += self.rad_ul[rr];
                }
                continue;
            }
            // Write in node order, so a sealed cell still sees the same
            // neighbours. Junctions and radiators need their own compliance.
            if rad_of[k] < 0 && !is_junction[k] {
                p[k] += pressure_gain[k] * flow_sum[k];
                continue;
            }
            let mut c = vol[k] / RHO_C2;
            // junction stability: local breathing mode ω² ≈ ΣL⁻¹/C must satisfy T²ω² ≤ 2.4
            if is_junction[k] && self.enable_junction_floor {
                let c_min = (t2 * inv_lsum[k]) / 2.4;
                if c < c_min {
                    c = c_min;
                }
            }
            let r = rad_of[k];
            if r < 0 {
                p[k] += (t / c) * flow_sum[k];
            } else {
                let r = r as usize;
                let a = if area[k] > 1e-4 { area[k] } else { 1e-4 };
                let lr = (8.0 * RHO) / (3.0 * PI * sqrt(PI * a));
                let rr = (128.0 * RHO * C_SOUND) / (9.0 * PI * PI * a);
                let p_old = p[k];
                // energy-safe: when the radiation inertance grows (aperture closing) conserve momentum
                let lp = self.rad_l_prev[r];
                let mut ul_prev = self.rad_ul[r];
                if lp > 0.0 && lr > lp {
                    ul_prev *= lp / lr;
                }
                self.rad_l_prev[r] = lr;
                // Crank–Nicolson coupling of the node and its parallel R–L load (A-stable, energy-
                // conserving for the reactive part): Lr ∝ A^-½ against C ∝ A makes the explicit form
                // unstable at small apertures. U_L lives at integer steps; the node sees its mean.
                let h = t / (2.0 * lr);
                let g = 0.5 / rr;
                let p_new = (p_old * (c * inv_t - 0.5 * h - g) + flow_sum[k] - ul_prev) / (c * inv_t + 0.5 * h + g);
                p[k] = p_new;
                let ul = ul_prev + h * (p_old + p_new);
                self.rad_ul[r] = ul;
                let ur = 0.5 * (ul_prev + ul) + g * (p_new + p_old);
                self.rad_u[r] = ur;
                rad_total += ur;
            }
        }
        let out = (rad_total - self.rad_prev_total) * inv_t;
        self.rad_prev_total = rad_total;
        self.out = out;
        out
    }

    fn compute_noise(&mut self) {
        // white noise power per Hz scales with fs: normalise to a 96 kHz reference
        let scale = self.noise_scale * sqrt(96000.0 / self.fs);
        let sat = 12000.0 * 12000.0 - RE_CRIT * RE_CRIT;
        for i in 0..self.noise.len() {
            let s = &mut self.noise[i];
            let a = self.branch_area[s.src];
            let u = self.u[s.src];
            let mut amp = 0.0;
            if a > self.closed_area {
                // Re = v·d_h/ν with d_h = 2√(A/π) → Re = |U|·2/(ν·√(πA))
                let half_perimeter = if self.slit_jet == Some(s.src) {
                    let length = self.port_slit[s.src];
                    length + a / length
                } else {
                    sqrt(PI * a)
                };
                let re = (u.abs() * 2.0) / (NU * half_perimeter);
                if re > RE_CRIT {
                    let x = re * re - RE_CRIT * RE_CRIT;
                    amp = (s.gain * scale * x) / (1.0 + x / sat); // bounded growth at very high Re
                    // The far palate only sees a fraction of a weak jet.
                    // Its momentum flux scales as flow²/area, hence Re².
                    // Keep the local source and the reverse jet unchanged.
                    if s.distant_wall && u > 0.0 {
                        amp *= crate::math::smoothstep(0.0, 6800.0 * 6800.0 - RE_CRIT * RE_CRIT, x);
                    }
                }
            }
            // white → high-pass (1st order) → 2nd-order low-pass
            let w = self.rng.bipolar() * 1.732;
            s.hp += (1.0 - s.hp_coef) * (w - s.hp); // s.hp holds a low-passed copy
            let hp_out = w - s.hp;
            s.lp1 += s.lp_coef * (hp_out - s.lp1);
            s.lp2 += s.lp_coef * (s.lp1 - s.lp2);
            s.level = amp;
            if amp == 0.0 {
                continue;
            }
            let v = amp * s.lp2;
            if u >= 0.0 {
                self.psrc[s.fwd] += v;
            } else {
                self.psrc[s.bwd] -= v;
            }
        }
        // Voiced glottal-jet vortex turbulence: broadband (1.5-12 kHz) dipole at the ventricular
        // folds, smoothly modulated by the glottal flow's ~1 ms vortex-convection envelope.
        if self.vt_gain > 0.0 || self.vt_gain_sm > 0.0 {
            self.vt_gain_sm += self.vt_gain_coef * (self.vt_gain - self.vt_gain_sm);
            if self.vt_gain_sm > 1e-12 {
                let u_g = self.u[self.vt_src];
                // A jet needs flow. Use the same Reynolds threshold as the
                // constrictions above, then smooth the turbulent fraction over
                // the convection time. No fixed hiss behind a closed glottis.
                let area = self.branch_area[self.vt_src];
                let threshold = 0.25 * RE_CRIT * RE_CRIT * NU * NU;
                let critical_sq = if self.slit_jet == Some(self.vt_src) {
                    let length = self.port_slit[self.vt_src];
                    let half_perimeter = length + area / length;
                    threshold * half_perimeter * half_perimeter
                } else {
                    threshold * PI * area
                };
                let flow_sq = u_g * u_g;
                let turbulent = if area > self.closed_area && flow_sq > critical_sq {
                    1.0 - critical_sq / flow_sq
                } else {
                    0.0
                };
                // A dipole's pressure grows with the root of the jet's section, so the breath swells
                // with each opening and follows the slow changes of the gap the folds leave.
                let turbulent = turbulent * sqrt(js_max(0.0, area) / VT_AREA);
                self.vt_env += self.vt_env_coef * (turbulent - self.vt_env);
                let w = self.vt_rng.bipolar() * 1.732;
                // 1st-order HP (1500 Hz) -> LP1 (5 kHz) -> LP2 (12 kHz). The old 2.2 and 4.8 kHz corners
                // left the voice 7 dB short of a real singer above 8 kHz (hill-climb log, 2026-12-25)
                self.vt_hp1 += (1.0 - self.vt_hp_coef) * (w - self.vt_hp1);
                let h1 = w - self.vt_hp1;
                self.vt_lp1 += self.vt_lp1_coef * (h1 - self.vt_lp1);
                self.vt_lp2 += self.vt_lp2_coef * (self.vt_lp1 - self.vt_lp2);
                let v = self.vt_gain_sm * scale * self.vt_env * self.vt_lp2;
                if u_g >= 0.0 {
                    self.psrc[self.vt_fwd] += v;
                } else {
                    self.psrc[self.vt_bwd] -= v;
                }
            }
        }
    }

    /// Total radiated volume velocity of radiator r.
    pub fn radiated_flow(&self, r: usize) -> f64 {
        self.rad_u[r]
    }

    /// Linearised element values at the *target* geometry (what the next block ramps to), for
    /// frequency-domain analysis. Same formulas as step(); kinetic losses are omitted (they
    /// vanish for small signals about zero mean flow).
    pub fn linear_elements(&self) -> LinearElements {
        let n = self.n_nodes;
        let nb = self.n_branches;
        let visc = sqrt((RHO * MU * self.viscous_omega) / 2.0) * self.viscous_scale;
        let a_t = &self.area_target;
        let dx = &self.dx_target;
        let mut l = vec![0.0; nb];
        let mut r = vec![0.0; nb];
        let mut r_hf = vec![0.0; nb];
        let mut open = vec![false; nb];
        let hf_on = self.hf_loss > 0.0;
        let t2_rho_c2_half = 0.5 * self.t * self.t * RHO_C2;
        for j in 0..nb {
            let a = self.b_a[j];
            let b = self.b_b[j];
            let ia = 1.0 / js_max(a_t[a], 1e-6);
            let ib = 1.0 / js_max(a_t[b], 1e-6);
            if self.b_kind[j] == KIND_SERIES {
                if js_min(a_t[a], a_t[b]) < self.closed_area {
                    continue;
                }
                open[j] = true;
                l[j] = 0.5 * RHO * (dx[a] * ia + dx[b] * ib);
                r[j] = 0.5 * visc * (self.wall_perim[a] * dx[a] * sqrt(a_t[a]) * ia * ia * self.visc_f[a] + self.wall_perim[b] * dx[b] * sqrt(a_t[b]) * ib * ib * self.visc_f[b]);
                if hf_on {
                    // as in step(), with its stability cap
                    let mut rh = self.hf_loss * r[j];
                    let va = js_max(a_t[a], self.min_node_area) * dx[a];
                    let vb = js_max(a_t[b], self.min_node_area) * dx[b];
                    let f_max = Self::hf_share_max(self.hf_cap, t2_rho_c2_half, l[j], va, vb);
                    if rh * self.hf_tau > f_max * l[j] {
                        rh = f_max * l[j] / self.hf_tau;
                    }
                    l[j] -= rh * self.hf_tau;
                    r_hf[j] = rh;
                }
            } else {
                let ap = self.port_area_target[j];
                if ap < self.closed_area {
                    continue;
                }
                open[j] = true;
                let ip = 1.0 / ap;
                let len = self.port_len[j];
                l[j] = self.port_load[j].inertance + RHO * len * ip + if self.port_half[j] { 0.5 * RHO * (dx[a] * ia + dx[b] * ib) } else { 0.0 };
                let w = self.port_slit[j];
                r[j] = (if w > 0.0 { 12.0 * MU * len * w * w * ip * ip * ip } else { visc * 2.0 * sqrt(PI) * len * sqrt(ap) * ip * ip }) + self.port_load[j].resistance;
            }
        }
        let mut c = vec![0.0; n];
        let mut wall_area = vec![0.0; n];
        for k in 0..n {
            let a = js_max(a_t[k], self.min_node_area);
            c[k] = (a * dx[k]) / RHO_C2;
            wall_area[k] = if self.has_wall[k] { self.wall_perim[k] * sqrt(a) * dx[k] } else { 0.0 };
        }
        LinearElements {
            n_nodes: n,
            n_branches: nb,
            a: self.b_a.clone(),
            b: self.b_b.clone(),
            l,
            r,
            r_hf,
            hf_tau: self.hf_tau,
            open,
            c,
            wall_area,
            wall_m: self.wall_m.clone(),
            wall_r: self.wall_r.clone(),
            wall_k: self.wall_k.clone(),
            wall_rad: self.wall_rad.clone(),
            fixed: self.fixed.clone(),
            rad_nodes: self.rad_nodes.clone(),
            rad_area: self.rad_nodes.iter().map(|&k| js_max(a_t[k], 1e-4)).collect(),
        }
    }

    /// Tube index of a node.
    pub fn tube_of_node(&self, node: usize) -> usize {
        self.node_tube[node]
    }

    /// Reset all acoustic state.
    pub fn reset(&mut self) {
        self.p.fill(0.0);
        self.vol_src1.fill(0.0);
        self.vol_src2.fill(0.0);
        self.u.fill(0.0);
        self.mom.fill(0.0);
        self.l_prev.fill(0.0);
        self.hf_lp.fill(0.0);
        self.hf_r_prev.fill(0.0);
        self.wall_y.fill(0.0);
        self.wall_v.fill(0.0);
        self.rad_ul.fill(0.0);
        self.rad_l_prev.fill(0.0);
        self.rad_prev_total = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_external_flow_pulse_is_not_a_wall_displacement_or_a_persistent_flow() {
        let mut net = AirwayNetwork::new(96000.);
        let cell = net.add_tube(TubeSpec::new("isolated", 1, 2., Area::Uniform(1.)));
        net.finalize();
        for (area, wall) in [(1., true), (0.5, false), (1.25, true)] {
            net.set_tube_targets(cell, &[area], None, None);
            net.snap_to_targets();
            net.enable_volume_source = wall;
            net.begin_block(16);
            let mut run = net.geometry_run(16, 16);
            let before = net.p[0];
            let after = before + (net.t / (2. * area / RHO_C2)) * 0.7;
            for i in 0..16 {
                if i == 7 {
                    net.ext_flow[0] = 0.7;
                }
                net.step_in_run(&mut run);
                assert_eq!(net.p[0], if i < 7 { before } else { after });
                assert_eq!(net.ext_flow[0], 0.);
                assert_eq!(net.vol_src1[0], 0.);
                assert_eq!(net.vol_src2[0], 0.);
            }
        }
    }

    #[test]
    fn moving_section_still_displaces_air_into_both_stationary_neighbours() {
        let mut net = AirwayNetwork::new(96000.0);
        let tube = net.add_tube(TubeSpec::new("tube", 7, 7.0, Area::Uniform(1.0)));
        let k = tube.node(3);
        net.add_radiation(tube.last_node());
        net.finalize();
        net.set_hf_loss(1.0, HF_CORNER_HZ);
        let mut minima = [1.0; 7];
        minima[3] = 0.04;
        net.set_tube_targets(tube, &[1.0; 7], None, Some(&minima));
        net.snap_to_targets();
        let mut areas = [1.0; 7];
        for phase in 0..7 {
            net.snap_to_targets();
            match phase {
                0 => areas[3] = 0.85,
                1 => minima[3] = 0.0,
                2 => minima[3] = 0.04,
                3 => {} // fully stationary, with nonzero waves and filter histories
                // The next fill must see new loss even with identical geometry.
                4 => net.set_hf_loss(0.0, HF_CORNER_HZ),
                5 => {
                    net.symmetric_kinetic = true;
                    net.set_hf_loss(12.0, HF_CORNER_HZ);
                }
                _ => {
                    net.energy_safe = false;
                    net.set_hf_loss(1.0, HF_CORNER_HZ);
                }
            }
            net.set_tube_targets(tube, &areas, None, Some(&minima));
            net.begin_block(64);
            let mut reference = net.clone();
            let mut run = net.geometry_run(64, 64);
            for i in 0..64 {
                if i == 7 {
                    net.ext_flow[k] = 2.0;
                    reference.ext_flow[k] = 2.0;
                }
                let p = net.step_in_run(&mut run);
                assert!(p.is_finite());
                assert_eq!(p.to_bits(), reference.step().to_bits());
                assert!(run.pass == Pass::Reuse);
                if phase < 3 {
                    assert_eq!(run.nodes, k..k + 1);
                } else {
                    assert!(run.nodes.is_empty());
                }
                if phase == 0 && i > 0 {
                    assert!(net.vol_src1[k - 1] > 0.0 && net.vol_src1[k + 1] > 0.0);
                }
                for (a, b) in [
                    (&net.p, &reference.p),
                    (&net.u, &reference.u),
                    (&net.branch_area, &reference.branch_area),
                    (&net.mom, &reference.mom),
                    (&net.l_prev, &reference.l_prev),
                    (&net.hf_lp, &reference.hf_lp),
                    (&net.hf_r_prev, &reference.hf_r_prev),
                    (&net.vol_src1, &reference.vol_src1),
                    (&net.vol_src2, &reference.vol_src2),
                ] {
                    assert!(a.iter().zip(b).all(|(x, y)| x.is_finite() && x.to_bits() == y.to_bits()));
                }
            }
        }
    }
}
