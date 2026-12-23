import { describe, expect, test } from "bun:test";
import { InferenceSession, Tensor } from "onnxruntime-web/wasm";
import { BudgetGuard, Denoiser, FRAME } from "./denoiser.ts";
import { fft, SIZE } from "./fft.ts";
import { levelDb, NoiseGate } from "./gate.ts";
import { Playout } from "./playout.ts";
import { Speakers, voiceLevel } from "./speakers.ts";

const MODEL = new URL("../../../crates/zenha-core/third_party/dpdfnet/", import.meta.url);
const read = (name: string) => Bun.file(new URL(name, MODEL)).arrayBuffer();
const floats = async (name: string) => new Float32Array(await read(name));

const steady = (level: number) => new Float32Array(FRAME).fill(level);
const LOUD = 0.1;
const QUIET = 0.001;

test("fft matches the definition and comes back", () => {
  const signal = Float64Array.from({ length: SIZE }, (_, n) => Math.sin(n * n));
  const re = signal.slice();
  const im = new Float64Array(SIZE);
  fft(re, im);
  let [sumRe, sumIm] = [0, 0];
  signal.forEach((sample, n) => {
    sumRe += sample * Math.cos((2 * Math.PI * 7 * n) / SIZE);
    sumIm -= sample * Math.sin((2 * Math.PI * 7 * n) / SIZE);
  });
  expect(re[7]).toBeCloseTo(sumRe, 8);
  expect(im[7]).toBeCloseTo(sumIm, 8);
  fft(im, re);
  signal.forEach((sample, n) => expect(re[n]! / SIZE).toBeCloseTo(sample, 10));
});

test("denoiser gives the same sound as the desktop app", async () => {
  const [input, expected, initial] = await Promise.all([
    floats("testdata/input_1s.f32"),
    floats("testdata/expected_1s.f32"),
    floats("dpdfnet2_48khz_hr.init_state.f32"),
  ]);
  const network = await InferenceSession.create(
    new Uint8Array(await read("dpdfnet2_48khz_hr.onnx")),
  );
  let state = new Tensor("float32", initial, [initial.length]);
  const denoiser = new Denoiser(async (spectrum) => {
    const spec = new Tensor("float32", spectrum, [1, 1, spectrum.length / 2, 2]);
    const { spec_e, state_out } = await network.run({ spec, state_in: state });
    state = state_out as typeof state;
    return spec_e!.data as Float32Array;
  });
  let worst = 0;
  for (let at = 0; at < input.length; at += FRAME) {
    const frame = input.slice(at, at + FRAME);
    const ready = await denoiser.process(frame);
    expect(ready).toBe(at > 0);
    if (ready) {
      frame.forEach((sample, n) => {
        worst = Math.max(worst, Math.abs(sample - expected[at - FRAME + n]!));
      });
    }
  }
  expect(worst).toBeLessThan(1e-5);
}, 30_000);

describe("noise gate", () => {
  test("measures the level in dBFS", () => {
    expect(levelDb(steady(LOUD))).toBeCloseTo(-20, 3);
    expect(levelDb(steady(0))).toBe(-100);
  });

  test("silences what is under the mark and passes speech whole", () => {
    const gate = new NoiseGate();
    for (let n = 0; n < 50; n += 1) {
      expect(gate.process(steady(QUIET), -45).every((sample) => sample === 0)).toBe(true);
    }
    expect(gate.open).toBe(false);
    gate.process(steady(LOUD), -45);
    expect(gate.open).toBe(true);
    expect(gate.process(steady(LOUD), -45)[0]).toBeCloseTo(LOUD, 6);
  });

  test("stays open between words and then closes", () => {
    const gate = new NoiseGate();
    gate.process(steady(LOUD), -45);
    for (let n = 0; n < 25; n += 1) gate.process(steady(QUIET), -45);
    expect(gate.open).toBe(true);
    for (let n = 0; n < 10; n += 1) gate.process(steady(QUIET), -45);
    expect(gate.open).toBe(false);
    expect(gate.process(steady(QUIET), -45)[FRAME - 1]).toBe(0);
  });

  test("does not flicker right under the mark", () => {
    const gate = new NoiseGate();
    gate.process(steady(10 ** (-44 / 20)), -45);
    for (let n = 0; n < 60; n += 1) gate.process(steady(10 ** (-49 / 20)), -45);
    expect(gate.open).toBe(true);
  });
});

describe("playout", () => {
  const pull = (playout: Playout) => {
    const block = new Float32Array(128);
    playout.pull(block);
    return block;
  };

  test("waits for the reserve and keeps the order", () => {
    const playout = new Playout(FRAME);
    playout.push(steady(1));
    expect(pull(playout)[0]).toBe(0);
    playout.push(steady(2));
    const heard = Array.from({ length: 7 }, () => [...pull(playout)]).flat();
    expect(heard.slice(0, FRAME).every((sample) => sample === 1)).toBe(true);
    expect(heard[FRAME]).toBe(2);
  });

  test("never holds more than 100 ms", () => {
    const playout = new Playout(0);
    for (let n = 1; n <= 30; n += 1) playout.push(steady(n));
    expect(pull(playout)[0]).toBe(21);
  });

  test("gives extra delay back while it is quiet", () => {
    const playout = new Playout(0);
    for (let n = 0; n < 6; n += 1) playout.push(steady(0));
    let owed = 0;
    const tick = (level: number) => {
      owed += 128;
      if (owed >= FRAME) {
        owed -= FRAME;
        playout.push(steady(level));
      }
      return pull(playout);
    };
    for (let n = 0; n < 10_000; n += 1) tick(0);
    let blocks = 0;
    while (!tick(1).includes(1)) blocks += 1;
    expect(blocks).toBeLessThan(12);
  });
});

describe("budget", () => {
  const run = (times: number[]) => {
    const guard = new BudgetGuard();
    return times.some((ms) => guard.record(ms));
  };

  test("accepts normal load, a slow start and a short stall", () => {
    expect(run([400, ...Array(400).fill(3), ...Array(30).fill(20), ...Array(400).fill(3)])).toBe(false);
  });

  test("gives up on a slow device", () => {
    expect(run(Array(200).fill(9))).toBe(true);
  });
});

test("a quiet voice counts as speaking until a short silence", () => {
  const report = new Map([
    ["out", { type: "outbound-rtp" }],
    ["in", { type: "inbound-rtp", audioLevel: 0.02 }],
  ]);
  expect(voiceLevel(report)).toBe(0.02);
  expect(voiceLevel()).toBe(0);
  const speakers = new Speakers();
  expect(speakers.update([["ana", 0], ["bia", 0.001]], 0)).toBe(false);
  expect(speakers.update([["ana", 0.02], ["bia", 0.001]], 100)).toBe(true);
  expect([speakers.has("ana"), speakers.has("bia")]).toEqual([true, false]);
  expect(speakers.update([["ana", 0]], 399)).toBe(false);
  expect(speakers.update([["ana", 0]], 400)).toBe(true);
  expect(speakers.has("ana")).toBe(false);
});
