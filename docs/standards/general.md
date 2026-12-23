# Regras gerais de Rust (GER)

Valem para todas as crates do workspace (`crates/*` e `xtask`).

A skill `rust-best-practices` serve de apoio para dúvidas de Rust em geral (clone, erros, testes, dispatch). Quando ela e estes arquivos divergirem, valem estes arquivos: o projeto não usa `missing_docs`, doc tests nem `insta`.

## GER-01: Sem `unwrap`, `expect`, `panic!`, `todo!` ou `dbg!` fora de testes

- Código de produção propaga erros com `?`, trata com `if let` / `let ... else` ou faz fallback seguro com `unwrap_or` / `unwrap_or_else`.
- Em `#[cfg(test)]`, `unwrap()`, `expect(...)`, `panic!(...)` e `dbg!(...)` são permitidos via `clippy.toml`.
- **Por quê:** pânico em thread de captura, sessão ou UI derruba a chamada de voz ou fecha o cliente sem recuperação.

## GER-02: Tratamento de erros (`thiserror` em libs, `anyhow` em binários)

- Crates de biblioteca (`zenha-protocol`, `zenha-core`) definem erros tipados com `#[derive(Debug, thiserror::Error)]` (`ValidationError`, `SessionError`, `ChatStoreError`).
- Binários (`zenha-client`, `zenha-server`, `zenha-e2e`) podem usar `anyhow::Result` na borda de inicialização/CLI, sempre com `.context("...")` ou `.with_context(|| ...)` em I/O.
- Não engula `Result` relevante com `let _ = ...`; descartes intencionais (como canal fechado no desligamento ou `request_repaint`) devem estar óbvios no contexto.

## GER-03: `unsafe` proibido fora de `zenha-core`

- O workspace define `unsafe_code = "deny"` em `[workspace.lints.rust]`.
- Nenhuma crate fora de `crates/zenha-core` pode conter blocos, funções, traits ou impls `unsafe`.
- Dentro de `zenha-core`, toda ocorrência exige `#[expect(unsafe_code, reason = "...")]` (nunca `#[allow(unsafe_code)]`) junto de um comentário `// SAFETY:` logo acima do bloco, explicando a invariante garantida (veja `CORE-03`).

## GER-04: Idioma de código, logs, docs e interface

- Identificadores (tipos, funções, variáveis, módulos, variantes) sempre em inglês.
- Logs (`tracing::info!`, `warn!`, `error!`, `debug!`, `trace!`) em inglês, começando em letra minúscula, com campos estruturados antes da mensagem (ex.: `tracing::warn!(room = %name, %err, "room lookup failed")`).
- Comentários de código em inglês: doc-comments (`//!`, `///`) e comentários de linha (`//`).
- Textos visíveis ao usuário na interface (`zenha-client`) e nos relatórios do `zenha-e2e` em português do Brasil.

## GER-05: Comentários mínimos e só quando o motivo não é óbvio

- Sem comentários narrativos que repetem o que a linha faz.
- Comente apenas invariantes não triviais, restrições de API do Windows/LiveKit, limiares de DSP/rede ou blocos `SAFETY:`.
- Comentário desatualizado em relação ao código é bug e deve ser corrigido ou removido.

## GER-06: Segredos nunca em logs, erros ou `Debug` derivado

- São segredos: senha, código de convite, segredo do dispositivo, código de recuperação ou de vínculo, chave de sala, JWT, URL de webhook e chave da API do LiveKit.
- Struct ou enum com segredo não deriva `Debug`: implementa `fmt::Debug` à mão omitindo o campo, ou guarda o valor num tipo que já se omite (`SecretText`, `DeviceSecret`, `RecoveryCode`, `RoomKey`).
- Nenhum log, erro HTTP ou texto de tela interpola um segredo. O log de diagnóstico enviado pelo cliente segue a mesma regra.

## GER-07: Dependências centralizadas em `[workspace.dependencies]`

- Toda dependência externa fica declarada em `[workspace.dependencies]` no `Cargo.toml` da raiz (preferencialmente com `default-features = false`) e é referenciada nas crates com `<dep>.workspace = true`.
- O que quebra em versão menor fica com versão exata (`=x.y.z`), sempre incluindo `livekit`. O fork de `livekit`, `libwebrtc` e `webrtc-sys` fica fixado por `rev` no `[patch.crates-io]`, com os três no mesmo commit.
- Nenhuma crate declara `version = "..."` inline no próprio `Cargo.toml`.

## GER-08: Supressão de lint só com `#[expect(..., reason = "...")]`

- Prefira corrigir o aviso do compilador ou do Clippy.
- Quando a supressão for necessária, use `#[expect(lint_name, reason = "...")]` no menor escopo possível, nunca `#![allow(...)]` nem supressões sem `reason`.
- `#[expect]` avisa automaticamente quando o lint deixa de disparar, evitando atributos mortos.

## GER-09: Conversões numéricas explícitas e aritmética segura

- Evite `as` entre inteiros quando houver risco de truncamento ou mudança de sinal (`u64` para `usize`/`u32`, `i64` para `u64`, `f32` para `i16`): prefira `try_from` com fallback explícito (`unwrap_or`) ou `.clamp(...)` antes do cast.
- Em cálculos de tempo, índices de buffer de áudio/vídeo e contadores, use `saturating_add`, `saturating_sub`, `saturating_mul` ou `saturating_duration_since`.

## GER-10: Refactor preserva comportamento e limpa código morto nas duas pontas

- Regra de validação, timeout, limpeza em `Drop`, log de erro ou checagem de permissão removida em refactor é bug até prova em contrário.
- Ao alterar ou remover uma variante de `Command`, `Event` ou rota HTTP, remova também tipos, handlers, mocks e traduções órfãs em todas as crates.

## GER-11: Constantes nomeadas para limites, tempos e tamanhos

- Timeouts, taxas de amostragem, tamanhos de quadro, limites de fila, intervalos de repaint e portas padrão ficam em `const` no topo do módulo (ou em `zenha-protocol` quando compartilhados).

## GER-12: Tamanho e clareza de funções e módulos

- Funções novas devem manter baixa complexidade e fluxo linear com `early return` (`let Some(...) = ... else { return ... };`) em vez de `if`/`match` muito aninhados.
- Ao acrescentar lógica nova independente a módulos extensos (`state/`, `session/`, `livekit_backend/`, `routes/`), extraia submódulos ou helpers coesos em vez de inflar o bloco monolítico.
