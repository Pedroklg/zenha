import { FRAME } from "./denoiser.ts";

const MAX_FRAMES = 10;
const CALM_BLOCKS = 375;

export class Playout {
  #frames: Float32Array[] = [];
  #offset = 0;
  #started = false;
  #spare = Number.POSITIVE_INFINITY;
  #blocks = 0;

  constructor(private prebuffer: number) {}

  get #samples() {
    return this.#frames.length * FRAME - this.#offset;
  }

  push(frame: Float32Array) {
    if (this.#blocks >= CALM_BLOCKS) {
      const extra = this.#spare >= FRAME + this.prebuffer;
      this.#blocks = 0;
      this.#spare = Number.POSITIVE_INFINITY;
      if (extra && frame.every((sample) => sample === 0)) return;
    }
    if (this.#frames.length >= MAX_FRAMES) {
      this.#frames.shift();
      this.#offset = 0;
    }
    this.#frames.push(frame);
  }

  pull(block: Float32Array) {
    this.#started ||= this.#samples >= this.prebuffer + block.length;
    if (!this.#started || this.#samples < block.length) return;
    for (let n = 0; n < block.length; n += 1) {
      block[n] = this.#frames[0]![this.#offset]!;
      this.#offset += 1;
      if (this.#offset === FRAME) {
        this.#frames.shift();
        this.#offset = 0;
      }
    }
    this.#blocks += 1;
    this.#spare = Math.min(this.#spare, this.#samples);
  }
}
