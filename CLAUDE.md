# zenha

App desktop Windows em Rust: salas de voz, chat de texto e transmissão de tela para um grupo pequeno de amigos. SFU: `livekit-server` auto-hospedado (binário pronto). App e servidor são em Rust; o webapp (`web/`) é em TypeScript.

Plano e tasks: `docs/plan.md`. Arquitetura: `docs/architecture.md`. Decisões: `docs/adr/`. Padrões de código e review: `docs/standards/` (leia o arquivo da área antes de mexer nela).

## Comandos

- `cargo ci`: fronteiras + fmt + clippy (`-D warnings`) + testes + webapp (`bun run check`) + `cargo deny`. Rode antes de dar uma task por concluída.
- `cargo review [base]`: checagens rápidas dos padrões. `/zenha-review`: review completo.
- `cargo lint`, `cargo server`, `cargo client`, `cargo fmt --all`.
- Alvo real: `x86_64-pc-windows-msvc`. Compile nativo no Windows, não no WSL.

## Regras de arquitetura

- Só `crates/zenha-core` pode depender de `livekit` e `libwebrtc`. Tipos do SDK não aparecem na API pública dela.
- `zenha-client` nunca importa `livekit`; conversa com `zenha-core` por `Command` (ida) e `Event` (volta), via canais.
- A thread da interface nunca bloqueia nem faz I/O. Rede e sessão rodam no runtime Tokio da `zenha-core`.
- `zenha-protocol` só tem tipos `serde`, sem I/O e sem async.
- Captura de tela fica atrás do trait `FrameSource`, para trocar o capturador sem mexer no resto.

## Regras de código

- Sem `unwrap`, `expect`, `panic!`, `todo!` ou `dbg!` fora de testes (lint).
- `unsafe` negado por lint; exceção só em `zenha-core`, com `#[expect(unsafe_code)]` e comentário `SAFETY:`.
- Erros: `thiserror` em libs, `anyhow` com `.context(...)` em binários.
- Código sem comentários; no máximo um comentário curto em trecho não trivial.
- Identificadores, logs e comentários de código em inglês; docs e texto de interface em português.
- Segredos nunca em log: `Config` tem `Debug` manual que os omite.
- Dependências em `[workspace.dependencies]`; `livekit` com versão exata e o fork dele fixado por `rev`.

## Versões de referência (crates.io, 2026-12-15)

`livekit` 0.15.0 (fork `Pedroklg/rust-sdks`, branch `zenha-0.15.0`), `libwebrtc` 0.5.2, `eframe` 0.38.1, `windows` 0.101.0 (WASAPI direto em `zenha-core/src/audio/wasapi_sys.rs`, sem a crate `wasapi`).

O SDK do LiveKit muda a API quase toda semana. Antes de usar uma função dele, confira a assinatura no código da versão fixada (`~/.cargo/registry/src/`) ou nos exemplos do repositório `livekit/rust-sdks`; não confie na memória.

`eframe` 0.38: `impl eframe::App` exige `fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame)`, não mais `update`.

## Arquivos proibidos

- Respeite o `.gitignore`: não leia nem edite arquivos ignorados.
- Nunca leia `.env`, `.env.*` (exceto `.env.example`), `*.tfvars`, `*.pem`, `*.key` ou `deploy/livekit.prod.yaml`. Se precisar de um valor deles, peça ao usuário, que envia anonimizado.

## Fluxo de trabalho

1. Pegue a próxima task em `docs/plan.md` e leia o critério "Pronto quando".
2. Implemente só o escopo da task; mudanças fora dele viram nota para o usuário.
3. Escreva testes para lógica sem dependência de hardware (protocolo, config, estado).
4. Rode `cargo ci`.
5. Antes do merge na `main`, rode `/zenha-review` se a branch for grande ou mexer em conta, permissão, servidor, protocolo, banco, instalação, `unsafe`, áudio ou vídeo. Corrija os bloqueantes.
6. Commit no padrão Conventional Commits, com `Refs: TNN`. Só faça commit ou push quando o usuário pedir.
7. Marque a task em `docs/plan.md`.

O que não dá para testar automaticamente (áudio, captura, GPU) precisa de teste manual no Windows; diga isso com clareza em vez de afirmar que funciona.
