import { env, InferenceSession, Tensor } from "onnxruntime-web/wasm";
import runtimeUrl from "onnxruntime-web/ort-wasm-simd-threaded.wasm?url";
import stateUrl from "../../../crates/zenha-core/third_party/dpdfnet/dpdfnet2_48khz_hr.init_state.f32?url";
import modelUrl from "../../../crates/zenha-core/third_party/dpdfnet/dpdfnet2_48khz_hr.onnx?url";
import { BudgetGuard, Denoiser } from "./denoiser.ts";

export type Failure = "slow" | "failed";
export type Report = "ready" | Failure;

const report = (message: Report) => self.postMessage(message);

async function bytes(url: string): Promise<ArrayBuffer> {
  const response = await fetch(url);
  if (!response.ok) throw new Error(`${url} answered ${response.status}`);
  return response.arrayBuffer();
}

async function load(): Promise<Denoiser> {
  env.wasm.numThreads = 1;
  env.wasm.wasmPaths = { wasm: runtimeUrl };
  const [model, initial] = await Promise.all([bytes(modelUrl), bytes(stateUrl)]);
  const network = await InferenceSession.create(new Uint8Array(model));
  let state = new Tensor("float32", new Float32Array(initial), [initial.byteLength / 4]);
  return new Denoiser(async (spectrum) => {
    const spec = new Tensor("float32", spectrum, [1, 1, spectrum.length / 2, 2]);
    const { spec_e, state_out } = await network.run({ spec, state_in: state });
    state = state_out as typeof state;
    return spec_e!.data as Float32Array;
  });
}

self.onmessage = async ({ data: port }: MessageEvent<MessagePort>) => {
  try {
    const denoiser = await load();
    const budget = new BudgetGuard();
    let queue = Promise.resolve();
    port.onmessage = ({ data: frame }: MessageEvent<Float32Array<ArrayBuffer>>) => {
      queue = queue
        .then(async () => {
          const started = performance.now();
          await denoiser.process(frame);
          if (budget.record(performance.now() - started)) report("slow");
          port.postMessage(frame, [frame.buffer]);
        })
        .catch((error) => {
          console.error("the noise suppression stopped", error);
          report("failed");
        });
    };
    report("ready");
  } catch (error) {
    console.error("could not load the noise suppression", error);
    report("failed");
  }
};
