import { fft, SIZE } from "./fft.ts";

export const FRAME = 480;
const BINS = SIZE / 2 + 1;

const WINDOW = Float64Array.from(
  { length: SIZE },
  (_, n) => Math.sin((Math.PI / 2) * Math.sin((Math.PI * (n + 0.5)) / SIZE) ** 2),
);

export type Network = (spectrum: Float32Array) => Promise<Float32Array>;

export class Denoiser {
  #input = new Float64Array(SIZE);
  #overlap = new Float64Array(SIZE);
  #re = new Float64Array(SIZE);
  #im = new Float64Array(SIZE);
  #spectrum = new Float32Array(BINS * 2);
  #primed = false;

  constructor(private network: Network) {}

  async process(frame: Float32Array): Promise<boolean> {
    if (!this.#primed) {
      this.#input.set(frame);
      this.#primed = true;
      frame.fill(0);
      return false;
    }
    this.#input.set(frame, FRAME);
    for (let n = 0; n < SIZE; n += 1) this.#re[n] = this.#input[n]! * WINDOW[n]!;
    this.#im.fill(0);
    this.#input.copyWithin(0, FRAME);
    fft(this.#re, this.#im);
    for (let bin = 0; bin < BINS; bin += 1) {
      this.#spectrum[bin * 2] = this.#re[bin]!;
      this.#spectrum[bin * 2 + 1] = this.#im[bin]!;
    }

    const clean = await this.network(this.#spectrum);
    for (let bin = 0; bin < BINS; bin += 1) {
      const mirror = (SIZE - bin) % SIZE;
      const edge = bin === 0 || bin === FRAME;
      const im = edge ? 0 : clean[bin * 2 + 1]!;
      this.#re[bin] = clean[bin * 2]!;
      this.#re[mirror] = clean[bin * 2]!;
      this.#im[mirror] = -im;
      this.#im[bin] = im;
    }
    fft(this.#im, this.#re);

    for (let n = 0; n < SIZE; n += 1) {
      this.#overlap[n]! += (this.#re[n]! * WINDOW[n]!) / SIZE;
    }
    frame.set(this.#overlap.subarray(0, FRAME));
    this.#overlap.copyWithin(0, FRAME);
    this.#overlap.fill(0, FRAME);
    return true;
  }
}

const BUDGET_FRAMES = 200;
const BUDGET_MS = 8;

export class BudgetGuard {
  #total = 0;
  #recent: number[] = [];

  record(ms: number): boolean {
    this.#recent.push(ms);
    this.#total += ms;
    if (this.#recent.length > BUDGET_FRAMES) this.#total -= this.#recent.shift()!;
    return this.#recent.length === BUDGET_FRAMES && this.#total > BUDGET_FRAMES * BUDGET_MS;
  }
}
