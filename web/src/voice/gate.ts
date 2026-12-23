import { FRAME } from "./denoiser.ts";

export const SILENCE_DB = -100;
const HYSTERESIS_DB = 6;
const HOLD_FRAMES = 25;
const ATTACK = 1 / 240;
const RELEASE = 1 / 3840;

export function levelDb(frame: Float32Array): number {
  const energy = frame.reduce((sum, sample) => sum + sample * sample, 0);
  return Math.max(SILENCE_DB, 10 * Math.log10(energy / frame.length));
}

export class NoiseGate {
  open = false;
  #hold = 0;
  #gain = 0;
  #delayed: Float32Array = new Float32Array(FRAME);

  process(frame: Float32Array, threshold: number): Float32Array {
    const present = levelDb(frame) >= (this.open ? threshold - HYSTERESIS_DB : threshold);
    if (present) {
      this.open = true;
      this.#hold = HOLD_FRAMES;
    } else if (this.#hold > 0) {
      this.#hold -= 1;
    } else {
      this.open = false;
    }
    const output = this.#delayed;
    this.#delayed = frame;
    for (let n = 0; n < FRAME; n += 1) {
      this.#gain = this.open
        ? Math.min(1, this.#gain + ATTACK)
        : Math.max(0, this.#gain - RELEASE);
      output[n]! *= this.#gain;
    }
    return output;
  }
}
