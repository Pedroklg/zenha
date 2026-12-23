# web

Regras de código e review: `docs/standards/web.md`.

Webapp do Zenha: React, Vite e `livekit-client`. Roda no computador e no celular, na mesma origem do `zenha-server`.

- `api.ts` fala HTTP com o servidor; `session.ts` guarda a sala, a mídia e o chat; as telas só leem a `Session` e chamam seus métodos.
- O protocolo é o de `zenha-protocol` e `zenha-core`: tópicos de dados, atributos e limites têm de bater com o app nativo.
- `voice/` trata o microfone: `voice.worklet.ts` junta quadros de 10 ms e aplica a porta de ruído, `voice.worker.ts` roda o DPDFNet com ONNX Runtime Web e `voice.ts` liga os dois ao LiveKit. `denoiser.ts` e `gate.ts` são portes de `zenha-core/src/audio`; mudou lá, mude aqui. O modelo vem de `crates/zenha-core/third_party/dpdfnet`, e o teste compara com a mesma referência do app.
- `voice/speakers.ts` decide quem está falando pelo volume medido no WebRTC; o aviso do servidor sozinho perde as vozes baixas.
- Aparelho que não acompanha a supressão reforçada cai para a reduzida, que é a do navegador.
- `cues/` tem os sons do app: `cargo run -p zenha-core --example cue_wavs PASTA`, convertidos com `ffmpeg -c:a libmp3lame -b:a 48k`.
- `text.ts` tem a lógica pura (links, cartões da Gamers Club, convite) e os testes.
- O convite e o vínculo chegam no fragmento da URL e somem dela na leitura. O código de recuperação nunca é guardado.
- A CSP do servidor não permite script, estilo ou `data:` embutidos; `wasm-unsafe-eval` existe só para o ONNX Runtime.
- Texto de interface em português; código em inglês e sem comentários.

`bun run dev` usa o servidor em `127.0.0.1:8787` (ou `ZENHA_SERVER`). `bun run check` roda tipos e testes; `bun run build` gera `dist/`.
