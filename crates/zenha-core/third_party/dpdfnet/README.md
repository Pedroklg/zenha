# Vendored DPDFNet-2 48 kHz model

Model from [Ceva-IP/DPDFNet](https://huggingface.co/Ceva-IP/DPDFNet) at revision
`dd6818d00f50c836fed43a6243ebe49116de5964`, licensed under Apache-2.0 (see `LICENSE`).
Paper: "DPDFNet: Boosting DeepFilterNet2 via Dual-Path RNN" (arXiv 2512.16420).

- `dpdfnet2_48khz_hr.onnx`: `onnx/dpdfnet2_48khz_hr.onnx`, SHA-256
  `7f0575a5cec0ba4ffd8f8bd657e06d007e4ccdd955d76faab922b9d3291dc14b`. Streaming graph: one STFT frame per call.
  Inputs `spec` `[1, 1, 481, 2]` (real, imaginary) and the flat state `[56436]`; outputs the enhanced frame
  and the next state.
- `dpdfnet2_48khz_hr.init_state.f32`: initial state (56436 little-endian `f32`), taken from the model's ONNX
  metadata (`erb_norm_init`, `spec_norm_init`, rest zero) by the `dpdfnet` 0.6.0 Python package, so the runtime
  does not have to read ONNX metadata.
- `testdata/input_1s.f32`, `testdata/expected_1s.f32`: 1 s of 48 kHz mono speech with keyboard and a background
  talker (samples in -1..1), and the output of the reference `dpdfnet.StreamEnhancer` fed 480 samples at a time
  (47520 samples: the first 480 come out only after the first full window).

Reference DSP (`dpdfnet` 0.6.0 `stream.py`): window 960 samples (20 ms), hop 480, Vorbis window
`w[n] = sin(pi/2 * sin^2(pi * (n + 0.5) / 960))`, `rfft(input * w)`, model, `irfft(out) * w`, overlap-add, and the
first 480 samples of the overlap buffer are final after each frame.
