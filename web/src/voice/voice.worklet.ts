import { FRAME } from "./denoiser.ts";
import { levelDb, NoiseGate, SILENCE_DB } from "./gate.ts";
import { Playout } from "./playout.ts";

declare class AudioWorkletProcessor {
  readonly port: MessagePort;
  constructor(options: { processorOptions: Options });
}
declare function registerProcessor(name: string, processor: typeof AudioWorkletProcessor): void;

export type Options = { threshold: number | null; enhanced: boolean };
export type Order = { threshold: number | null } | { denoiser: MessagePort } | { stop: true };
export type Reading = { level: number; open: boolean };

const METER_FRAMES = 8;
const MAX_PENDING = 8;

class Voice extends AudioWorkletProcessor {
  #threshold: number | null;
  #denoiser?: MessagePort;
  #gate = new NoiseGate();
  #playout: Playout;
  #frame = new Float32Array(FRAME);
  #filled = 0;
  #pending = 0;
  #running = true;
  #measured = 0;
  #level = SILENCE_DB;

  constructor(options: { processorOptions: Options }) {
    super(options);
    const { threshold, enhanced } = options.processorOptions;
    this.#threshold = threshold;
    this.#playout = new Playout(enhanced ? 2 * FRAME : 0);
    this.port.onmessage = ({ data }: MessageEvent<Order>) => {
      if ("threshold" in data) this.#threshold = data.threshold;
      if ("stop" in data) this.#running = false;
      if ("denoiser" in data) {
        this.#denoiser = data.denoiser;
        this.#denoiser.onmessage = ({ data: frame }: MessageEvent<Float32Array>) => {
          this.#pending -= 1;
          this.#finish(frame);
        };
      }
    };
  }

  process(inputs: Float32Array[][], outputs: Float32Array[][]) {
    const output = outputs[0]![0]!;
    const input = inputs[0]?.[0];
    for (let n = 0; n < output.length; n += 1) {
      this.#frame[this.#filled] = input?.[n] ?? 0;
      this.#filled += 1;
      if (this.#filled === FRAME) {
        this.#capture(this.#frame);
        this.#frame = new Float32Array(FRAME);
        this.#filled = 0;
      }
    }
    this.#playout.pull(output);
    return this.#running;
  }

  #capture(frame: Float32Array) {
    if (!this.#denoiser || frame.every((sample) => sample === 0)) {
      this.#finish(frame);
    } else if (this.#pending < MAX_PENDING) {
      this.#pending += 1;
      this.#denoiser.postMessage(frame, [frame.buffer]);
    }
  }

  #finish(frame: Float32Array) {
    this.#level = Math.max(this.#level, levelDb(frame));
    const off = this.#threshold === null;
    this.#playout.push(off ? frame : this.#gate.process(frame, this.#threshold!));
    this.#measured += 1;
    if (this.#measured === METER_FRAMES) {
      const reading: Reading = { level: this.#level, open: off || this.#gate.open };
      this.port.postMessage(reading);
      this.#measured = 0;
      this.#level = SILENCE_DB;
    }
  }
}

registerProcessor("zenha-voice", Voice);
