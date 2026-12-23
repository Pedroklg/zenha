import type { AudioProcessorOptions, Track, TrackProcessor } from "livekit-client";
import type { Options, Order, Reading } from "./voice.worklet.ts";
import workletUrl from "./voice.worklet.ts?worker&url";
import type { Failure, Report } from "./voice.worker.ts";
import VoiceWorker from "./voice.worker.ts?worker";

const SAMPLE_RATE = 48_000;

type Events = { onReading: (reading: Reading) => void; onFail: (reason: Failure) => void };

export class Voice implements TrackProcessor<Track.Kind.Audio, AudioProcessorOptions> {
  name = "zenha-voice";
  processedTrack?: MediaStreamTrack;
  #context?: AudioContext;
  #source?: MediaStreamAudioSourceNode;
  #node?: AudioWorkletNode;
  #worker?: Worker;

  constructor(
    private options: Options,
    private events: Events,
  ) {}

  async init({ track }: { track: MediaStreamTrack }) {
    try {
      await this.#open(track);
    } catch (error) {
      console.error("could not process the microphone", error);
      await this.destroy();
      this.events.onFail("failed");
    }
  }

  async #open(track: MediaStreamTrack) {
    const context = new AudioContext({ sampleRate: SAMPLE_RATE, latencyHint: "interactive" });
    this.#context = context;
    await context.audioWorklet.addModule(workletUrl);
    const node = new AudioWorkletNode(context, this.name, {
      numberOfInputs: 1,
      outputChannelCount: [1],
      channelCount: 1,
      channelCountMode: "explicit",
      processorOptions: this.options,
    });
    this.#node = node;
    node.port.onmessage = ({ data }: MessageEvent<Reading>) => this.events.onReading(data);
    const output = context.createMediaStreamDestination();
    output.channelCount = 1;
    node.connect(output);
    this.#connect(track);
    context.onstatechange = () => this.#wake();
    this.#wake();
    this.processedTrack = output.stream.getAudioTracks()[0];
    if (this.options.enhanced) this.#startDenoiser();
  }

  #wake() {
    const state = this.#context?.state;
    if (state && state !== "running" && state !== "closed") {
      this.#context?.resume().catch(() => {});
    }
  }

  #connect(track: MediaStreamTrack) {
    if (!this.#context || !this.#node) return;
    this.#source?.disconnect();
    this.#source = this.#context.createMediaStreamSource(new MediaStream([track]));
    this.#source.connect(this.#node);
  }

  #startDenoiser() {
    const { port1, port2 } = new MessageChannel();
    this.#worker = new VoiceWorker();
    this.#worker.onmessage = ({ data }: MessageEvent<Report>) => {
      if (data === "ready") this.#node?.port.postMessage({ denoiser: port2 }, [port2]);
      else this.events.onFail(data);
    };
    this.#worker.onerror = () => this.events.onFail("failed");
    this.#worker.postMessage(port1, [port1]);
  }

  setThreshold(threshold: number | null) {
    this.options.threshold = threshold;
    this.#order({ threshold });
  }

  #order(order: Order) {
    this.#node?.port.postMessage(order);
  }

  async restart({ track }: { track: MediaStreamTrack }) {
    this.#connect(track);
    this.#wake();
  }

  async destroy() {
    this.#order({ stop: true });
    this.#worker?.terminate();
    this.#source?.disconnect();
    this.#node?.disconnect();
    this.processedTrack?.stop();
    this.processedTrack = undefined;
    const context = this.#context;
    this.#context = undefined;
    if (context) {
      context.onstatechange = null;
      await context.close();
    }
  }
}
