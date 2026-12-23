# web

Webapp do Zenha: React, Vite e `livekit-client`. Roda no computador e no celular, na mesma origem do `zenha-server`.

- `api.ts` fala HTTP com o servidor; `session.ts` guarda a sala, a mídia e o chat; as telas só leem a `Session` e chamam seus métodos.
- O protocolo é o de `zenha-protocol` e `zenha-core`: tópicos de dados, atributos e limites têm de bater com o app nativo.
- `text.ts` tem a lógica pura (links, cartões da Gamers Club, convite) e os testes.
- O convite e o vínculo chegam no fragmento da URL e somem dela na leitura. O código de recuperação nunca é guardado.
- A CSP do servidor não permite script, estilo ou `data:` embutidos.
- Texto de interface em português; código em inglês e sem comentários.

`bun run dev` usa o servidor em `127.0.0.1:8787` (ou `ZENHA_SERVER`). `bun run check` roda tipos e testes; `bun run build` gera `dist/`.
