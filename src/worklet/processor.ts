/**
 * CHIMERA AudioWorklet processor: the Rust engine (wasm) on the audio thread.
 *
 * Messages map to engine calls as they arrive (between render quanta, on this thread), so their
 * order is the order they take effect. process() schedules a long plan's next piece, renders,
 * measures load and posts fixed-size telemetry (~60 Hz). If the engine traps (a bug), the processor
 * outputs silence from then on and reports once; the main thread may build a new node, which
 * restarts playback state.
 */
import { MAX_SCHEDULE, schedulePiece, writeSteps, fromUtf8, utf8, setArtic, setBody, setSource, setStage, type EngineExports } from "../wasm/wire.ts";
import { TELE_HEADER, TELE_LABELS, decodeTelemetry, telemetryLength, type TelemetryScratch } from "./telemetry.ts";
import { FoldMotion, TELEMETRY_BLOCKS } from "./foldMotion.ts";
import { VOWEL_PROFILES, type ToWorklet, type FromWorklet, type TelemetryMessage } from "./protocol.ts";
import type { BodyMix, CreatureTelemetry, Gesture } from "../wasm/types.ts";

// Minimal AudioWorkletGlobalScope typings
declare const sampleRate: number;
declare function registerProcessor(name: string, ctor: unknown): void;
declare class AudioWorkletProcessor {
  readonly port: MessagePort;
  constructor(options?: unknown);
}

/** What the engine says about the creature it switched to (crates/chimera-wasm/src/lib.rs). */
interface CreatureInfo {
  id: string;
  params: string[];
  calls: string[];
  tubes: { name: string; n: number }[];
  sources: string[];
}

class ChimeraProcessor extends AudioWorkletProcessor {
  private readonly x: EngineExports;
  private readonly h: number;
  private failed = false;
  private output?: Float32Array;
  private right?: Float32Array;
  private stageScope?: Float32Array;
  private stageView?: Float64Array;
  private telemetryOn = true;
  // postMessage clones these arrays before the next snapshot can reuse them.
  private readonly telemetryScratch: TelemetryScratch = [];
  private telemetryView?: Float64Array;
  private labelView?: Uint8Array;
  private foldScope?: FoldMotion;
  private breathScope?: Float32Array;
  private breathView?: Float64Array;
  private blocks = 0;
  private load = 0;
  private creature: CreatureInfo | null = null;
  /**
   * A long plan's rest, with the offset its first piece got and a vibrato sent since (NaN: none).
   * One at most: only Speak and Sing plans are that long, and they replace.
   */
  private rest: { gestures: readonly Gesture[]; i: number; off: number; vibrato: number } | null = null;
  /** A schedule message encoded a piece since the last render, so process() skips its own. */
  private sent = false;

  constructor(options: { processorOptions: { module: WebAssembly.Module } }) {
    super();
    this.x = new WebAssembly.Instance(options.processorOptions.module, {}).exports as unknown as EngineExports;
    this.h = this.x.engine_new(sampleRate);
    this.port.onmessage = (e: MessageEvent<ToWorklet>) => {
      if (this.failed) return;
      try {
        this.handle(e.data);
      } catch (err) {
        this.fail(err);
      }
    };
    this.postReady();
  }

  private post(msg: FromWorklet): void {
    this.port.postMessage(msg);
  }

  private fail(err: unknown): void {
    if (this.failed) return;
    this.failed = true;
    this.post({ type: "error", message: `engine stopped: ${String(err)}` });
  }

  private get mem(): ArrayBuffer {
    return this.x.memory.buffer;
  }

  /** the build it was last given (the engine clamps it, the UI's dials never leave the range) */
  private build: Partial<BodyMix> = {};

  private body(): BodyMix {
    return { ...this.build, female: this.x.engine_body_female(this.h), child: this.x.engine_body_child(this.h) };
  }

  private postReady(): void {
    this.foldScope?.reset();
    const x = this.x, h = this.h;
    this.post({ type: "ready", sampleRate, body: this.body(), nPh: x.engine_n_ph(h), nOr: x.engine_n_or(h), creature: this.creature?.id ?? "human" });
  }

  /** A JSON call on this instance's engine (non-real-time: creature switches). */
  private engineJson<T>(fn: string, args: Record<string, unknown>): T {
    const x = this.x;
    const bytes = utf8(JSON.stringify(args));
    const p = x.chimera_alloc(bytes.length);
    new Uint8Array(this.mem, p, bytes.length).set(bytes);
    const status = x[fn](this.h, p, bytes.length);
    x.chimera_free(p, bytes.length);
    const v = JSON.parse(fromUtf8(new Uint8Array(this.mem, x.chimera_result_ptr(), x.chimera_result_len())));
    if (status !== 0) throw new Error(v.error);
    return v as T;
  }

  private handle(m: ToWorklet): void {
    const x = this.x, h = this.h;
    switch (m.type) {
      case "body":
        {
          const { female, child, ...build } = m.body;
          this.build = build;
          setBody(x, h, m.body);
        }
        // the new voice starts with an empty score and its clock at zero: the rest would land late
        this.rest = null;
        this.postReady();
        break;
      case "artic":
        setArtic(x, h, m.values, m.tipFree);
        break;
      case "stage":
        setStage(x, h, m.values);
        break;
      case "vowelDynamics":
        x.engine_set_vowel_dynamics(h, m.amount, VOWEL_PROFILES.indexOf(m.profile));
        break;
      case "bodyMass": {
        // A separate command borrows the record scratch between schedule calls.
        // No new gesture fields and no parsing of the atlas on the audio thread.
        const count = m.rows.length / 11;
        if (!Number.isInteger(count) || count > MAX_SCHEDULE) break;
        const view = new DataView(this.mem, x.engine_records(h), m.rows.byteLength);
        for (let i = 0; i < m.rows.length; i++) view.setFloat64(i * 8, m.rows[i], true);
        x.engine_set_body_masses(h, count);
        break;
      }
      case "source":
        setSource(x, h, m.values);
        break;
      case "gate":
        x.engine_set_gate(h, m.level);
        break;
      case "telemetry":
        this.telemetryOn = m.enabled;
        this.foldScope?.reset();
        break;
      case "breathScope":
        this.breathScope = m.enabled ? new Float32Array(4) : undefined;
        this.stageScope = m.enabled ? new Float32Array(8) : undefined;
        this.breathView = undefined;
        break;
      case "foldScope":
        this.foldScope = m.enabled ? new FoldMotion() : undefined;
        break;
      case "schedule": {
        // planning happened on the main thread; the engine shifts the gestures onto its clock. A
        // record area's worth goes in now and the rest a piece a render quantum, none in this one,
        // so no quantum encodes more than a piece. A piece is minutes of speech: the rest is in long
        // before it plays
        if (m.replace) this.rest = null;
        const r = { gestures: m.gestures, i: 0, off: 0, vibrato: NaN };
        const off = (r.off = schedulePiece(x, h, r, m.lead ?? 0.03, m.replace));
        if (r.i < r.gestures.length) this.rest = r;
        this.sent = true;
        if (m.segments.length) this.post({ type: "planned", id: m.id, t0: off, end: m.end + off, segments: m.segments.map((s) => ({ ...s, t0: s.t0 + off, t1: s.t1 + off })) });
        break;
      }
      case "stopSpeech":
        x.engine_stop_speech(h);
        this.rest = null;
        break;
      case "release":
        x.engine_release(h, m.tag);
        break;
      case "sungVibrato":
        x.engine_set_sung_vibrato(h, m.cents);
        // it changes what's in the score; the rest takes it as it goes in
        if (this.rest) this.rest.vibrato = m.cents;
        break;
      case "beat": {
        const n = m.steps ? writeSteps(this.mem, x.engine_records(h), m.steps) : 0;
        x.engine_set_beat(h, m.steps ? 1 : 0, n, m.bpm ?? NaN, m.swing ?? NaN, m.playing === undefined ? 2 : m.playing ? 1 : 0);
        // stopping a playing beat empties the score (the UI sends a stop only then)
        if (m.playing === false) this.rest = null;
        break;
      }
      case "beatHit":
        writeSteps(this.mem, x.engine_records(h), [{ id: m.id, note: m.note, accent: m.accent }]);
        x.engine_beat_hit(h);
        break;
      case "creature":
        this.creature = m.id === "human" ? (x.engine_set_human(h), null) : this.engineJson<CreatureInfo>("engine_set_creature", { id: m.id, params: m.params ?? {} });
        this.postReady();
        break;
      case "cparams": {
        const c = this.creature;
        if (!c) break;
        for (const [k, val] of Object.entries(m.values)) {
          const i = c.params.indexOf(k);
          if (i >= 0) x.engine_creature_param(h, i, val);
        }
        break;
      }
      case "call": {
        const i = this.creature ? this.creature.calls.indexOf(m.id) : -1;
        if (i >= 0) x.engine_play_call(h, i, m.pitch ?? NaN, m.amp ?? NaN);
        break;
      }
      case "stopCall":
        x.engine_stop_call(h);
        break;
    }
  }

  process(_inputs: Float32Array[][], outputs: Float32Array[][]): boolean {
    const out = outputs[0];
    if (!out || out.length === 0) return true;
    const ch0 = out[0];
    if (this.failed) {
      for (const ch of out) ch.fill(0);
      return true;
    }
    const t0 = Date.now();
    try {
      // a long plan's next piece, in the load the app measures (it picks the 32 kHz fallback)
      if (this.sent) this.sent = false;
      else if (this.rest) this.feed();
      const p = out.length > 1
        ? this.x.engine_render_stereo(this.h, ch0.length)
        : this.x.engine_render(this.h, ch0.length);
      const mem = this.mem;
      if (this.output?.buffer !== mem || this.output.byteOffset !== p || this.output.length !== ch0.length) {
        this.output = new Float32Array(mem, p, ch0.length);
      }
      ch0.set(this.output);
      if (out.length > 1) {
        const r = this.x.engine_right(this.h);
        if (this.right?.buffer !== mem || this.right.byteOffset !== r || this.right.length !== ch0.length) {
          this.right = new Float32Array(mem, r, ch0.length);
        }
        out[1].set(this.right);
        for (let c = 2; c < out.length; c++) out[c].set(ch0);
      }
      if (this.foldScope && this.telemetryOn && !this.creature) this.foldScope.sample(this.x, this.h);
    } catch (err) {
      for (const ch of out) ch.fill(0);
      this.fail(err);
    }
    const dt = Date.now() - t0;
    const budget = (ch0.length / sampleRate) * 1000;
    this.load += 0.05 * (dt / budget - this.load);
    if (this.telemetryOn && !this.failed && ++this.blocks % TELEMETRY_BLOCKS === 0) {
      try {
        if (this.creature) this.post({ type: "ctelemetry", t: this.creatureTelemetry(this.creature), load: this.load });
        else this.post(this.humanTelemetry());
      } catch (err) {
        this.fail(err);
      }
    }
    return true;
  }

  /** The next piece of a long plan's rest, on the offset its first piece got. */
  private feed(): void {
    const x = this.x, h = this.h, r = this.rest!;
    schedulePiece(x, h, r, r.off - x.engine_clock(h), false);
    if (!Number.isNaN(r.vibrato)) x.engine_set_sung_vibrato(h, r.vibrato);
    if (r.i === r.gestures.length) this.rest = null;
  }

  /** The human voice's telemetry block → the message the UI reads. */
  private humanTelemetry(): TelemetryMessage {
    const x = this.x, h = this.h;
    const p = x.engine_telemetry(h);
    const labels = x.engine_tele_labels(h), mem = this.mem;
    // A new body can change the slice lengths even if the allocation stayed put.
    let block = this.telemetryView;
    if (block?.buffer !== mem || block.byteOffset !== p) block = new Float64Array(mem, p, TELE_HEADER);
    const length = telemetryLength(block);
    if (block.length !== length) block = new Float64Array(mem, p, length);
    this.telemetryView = block;
    if (this.labelView?.buffer !== mem || this.labelView.byteOffset !== labels) {
      this.labelView = new Uint8Array(mem, labels, TELE_LABELS);
    }
    const { t, nPh, nOr } = decodeTelemetry(block, this.labelView, this.telemetryScratch);
    const message: TelemetryMessage = {
      type: "telemetry",
      t,
      load: this.load,
      body: this.body(),
      nPh,
      nOr,
      beatStep: x.engine_beat_step(h),
      pharynxWidth: x.engine_pharynx_width(h),
    };
    if (this.foldScope) message.foldMotion = this.foldScope.packet();
    if (this.breathScope) {
      const ptr = x.engine_breath_motion(h);
      if (this.breathView?.buffer !== this.mem || this.breathView.byteOffset !== ptr) {
        this.breathView = new Float64Array(this.mem, ptr, 4);
      }
      this.breathScope.set(this.breathView);
      message.breathMotion = this.breathScope;
    }
    if (this.stageScope) {
      const ptr = x.engine_stage_motion(h);
      if (this.stageView?.buffer !== this.mem || this.stageView.byteOffset !== ptr) {
        this.stageView = new Float64Array(this.mem, ptr, 8);
      }
      this.stageScope.set(this.stageView);
      message.stageMotion = this.stageScope;
    }
    return message;
  }

  /** A creature's telemetry block → the message the UI reads (names from the switch's info). */
  private creatureTelemetry(c: CreatureInfo): CreatureTelemetry {
    const x = this.x, h = this.h;
    const len = 4 + c.params.length + c.tubes.reduce((s, t) => s + 2 * t.n, 0) + c.sources.length;
    const b = new Float64Array(this.mem, x.engine_creature_telemetry(h), len);
    const [gate, outRms, clock, call] = b;
    let o = 4;
    const params: Record<string, number> = {};
    for (const k of c.params) params[k] = b[o++];
    const tubes: CreatureTelemetry["tubes"] = {};
    for (const t of c.tubes) {
      const areas = Float32Array.from(b.subarray(o, (o += t.n)));
      const rms = Float32Array.from(b.subarray(o, (o += t.n)));
      tubes[t.name] = { areas, rms };
    }
    const source: Record<string, number> = {};
    for (const k of c.sources) source[k] = b[o++];
    return { kind: "creature", id: c.id, params, gate, outRms, clock, tubes, source, call: call >= 0 ? c.calls[call] : null };
  }
}

registerProcessor("chimera", ChimeraProcessor);
