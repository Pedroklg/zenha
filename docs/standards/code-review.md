# Guia de code review do Zenha

Checklist para revisar uma branch, commit ou worktree de agente contra os padrões de `docs/standards/`. Formato dos achados e severidades em [README.md](README.md).

## Quando revisar

Antes do merge na `main`, rode `/zenha-review` se a branch for grande (mais de uns 10 arquivos de código) ou mexer em conta, permissão, servidor, protocolo, banco, instalação, `unsafe`, áudio ou vídeo. Mudança pequena fora disso passa só com `cargo ci`. Bloqueante impede o merge.

## Antes de começar

1. Rode as verificações automáticas em modo somente leitura (sem `--fix` e sem reescrever arquivos):
   - `cargo review <base>` (`cargo xtask review-checks`)
   - `cargo clippy --workspace --all-targets -- -D warnings`
   - `bun run check` em `web/`, se o diff tocar `web/`, `zenha-protocol` ou `zenha-core/src/audio`
2. Leia o escopo da mudança (objetivo do commit ou `AGY_BRIEF.md` quando for worktree de agente).
3. Separe o diff por área e comece pelas de maior risco: servidor e contas, protocolo, banco, `unsafe`, sessão e mídia. Interface, testes e docs vêm depois.
4. Diff muito grande é revisado por área, uma de cada vez, e a resposta diz o que ficou de fora.

## Checklist de bloqueantes

Confira os que se aplicam às áreas tocadas:

1. **Fronteira do SDK LiveKit (`CORE-01`, `UI-01`):** outra crate importou `livekit` ou `libwebrtc`, ou a API pública de `zenha-core` expôs tipo do SDK?
2. **Bloqueio na thread da UI (`UI-02`):** função chamada no ciclo de quadro faz rede, disco, Credential Manager, `recv()` ou `sleep`?
3. **Bloqueio ou deadlock no Tokio (`CORE-06`, `SRV-05`, `SRV-02`):** há guard síncrono vivo através de `.await`, ou I/O síncrono, SQLite ou Argon2 direto em `async fn`?
4. **Pânico em produção (`GER-01`, `CORE-08`, `GER-09`):** entrou `unwrap`, `expect`, `panic!`, `unreachable!` alcançável ou indexação `slice[i]` sem checagem de limite?
5. **Memória e FFI (`GER-03`, `CORE-03`, `CORE-04`):** o `// SAFETY:` prova a invariante? Handle, COM e memória de C são soltos em todos os caminhos? Código seguro alterado quebra invariante citada em outro `SAFETY:`?
6. **Cancelamento e vazamento (`CORE-07`, `CORE-10`, `WEB-05`, `WEB-06`):** thread, tarefa, trilha ou worker fica vivo ao sair? Ramo de `select!` perde estado? Operação da sala anterior mexe na atual?
7. **Compatibilidade (`PROTO-03`):** app ou webapp da versão anterior continua funcionando com este servidor, e o contrário? Campo, rota, tópico ou variante de enum mudou sem ser só acréscimo?
8. **Ligação de ponta a ponta (`CORE-12`, `WEB-03`):** variante nova é tratada na sessão, no cliente, no `--demo` e no `zenha-e2e`? Limite ou tópico repetido em `web/` ficou diferente?
9. **Autorização (`SRV-03`, `SRV-04`, `SRV-09`):** a rota confia em identidade, papel ou sala vindos do body? Moderador alcança sala que não modera? Token sai com escopo além da sala?
10. **Contas e dispositivos (`SRV-02`, `SRV-10`):** código de uso único pode ser usado duas vezes ao mesmo tempo? Revogação deixa acesso aberto? Tentativa errada escapa do limite?
11. **Segredos (`GER-06`, `SRV-01`, `WEB-02`, `OPS-06`):** segredo apareceu em log, erro, `Debug`, URL, tela ou arquivo rastreado pelo git?
12. **Conteúdo de fora (`WEB-01`, `WEB-04`, `UI-07`, `SRV-12`):** texto, link, arquivo ou webhook de terceiros chega à tela ou ao disco sem validação? A CSP afrouxou?
13. **Dados de quem já usa (`SRV-11`, `OPS-07`):** a migração roda duas vezes, abre banco antigo com dados e permite voltar? Rodar a instalação de novo mantém chaves e senhas?
14. **Mídia que se recupera (`CORE-13`, `CORE-14`, `CORE-15`, `WEB-07`):** falha de GPU, encoder, P2P ou supressão deixa a chamada muda, preta ou travada?
15. **Regressão e testes (`GER-10`, `TST-01`, `TST-04`, `TST-06`):** sumiu validação, limite ou teste? O teste novo falharia se o código quebrasse?

## Improvements e observations frequentes

- **Improvements:**
  - Alocação, log ou lock por quadro em áudio ou vídeo, ou mudança de desempenho sem medida (`CORE-09`).
  - Solução maior que o problema: abstração, opção ou dependência que ninguém pediu (`GER-12`, `WEB-10`).
  - `anyhow` em lib, ou binário sem `.context(...)` (`GER-02`).
  - Idioma trocado em identificador, log, comentário ou interface (`GER-04`).
  - Estado mutado direto em `views/*.rs` em vez de `UserAction` -> `AppState` (`UI-03`), ou `--demo` quebrado (`UI-09`).
  - Rota sem teste com `oneshot` (`TST-02`), tipo de protocolo sem round-trip (`PROTO-04`), ou `std::env::var` fora de `from_lookup` (`SRV-08`).
  - Cast `as` com risco de truncamento (`GER-09`).
  - Botão sem rótulo ou inacessível pelo teclado no webapp (`WEB-09`).
- **Observations:** nome genérico, comentário narrativo, função longa que melhora com early return. No máximo 5 por review: escolha as que mais ajudam.

## Prova antes de reportar

- Todo achado cita `arquivo:linha` do código atual e o caso concreto que dá errado: entrada ou estado, e o resultado.
- Comportamento de biblioteca ou do Windows é conferido na fonte da versão fixada ou na documentação. Sem confirmação, vira **dúvida**, não bloqueante.
- Antes de reportar, procure quem já trata o caso: chamador, função chamada, tipo, transação, CSP.

## Divisão entre máquina e revisor

Não repita no review o que `cargo fmt`, `cargo clippy`, `tsc` ou `cargo review` já acusaram.

O `cargo ci` roda as checagens de fronteira (`CORE-01`, `PROTO-01`, `GER-03`, `GER-07`, `OPS-06`, `WEB-01`, `WEB-02`); o `cargo review` roda essas e as demais da tabela. `GER-04`, `TST-04` e `CORE-12` saem como `warning` (heurística); o resto é `error`.

| Regra | O que a máquina já pega | O que o revisor confere no código |
|---|---|---|
| `GER-01`, `GER-08` | Clippy `unwrap_used`, `expect_used`, `panic`, `todo`, `dbg_macro`, `allow_attributes`, `allow_attributes_without_reason` | Indexação sem checagem de limite, `unreachable!()` injustificado, validade do `reason` |
| `GER-02` | Clippy `unused_must_use` | `let _ = ...` engolindo erro relevante, `anyhow` em libs, falta de `.context(...)` em binários |
| `GER-03`, `CORE-03` | Rustc `unsafe_code = "deny"`, Clippy `undocumented_unsafe_blocks`, `xtask review-checks` | Se `unsafe` é necessário e se o `// SAFETY:` prova a invariante |
| `GER-04` | `xtask review-checks`: log que começa com palavra em maiúscula | Idioma de identificadores, logs, comentários e interface |
| `GER-06`, `SRV-01` | `xtask review-checks`: `#[derive(Debug)]` em struct ou enum com campo de nome secreto conhecido | Segredo em log, resposta HTTP ou campo com outro nome |
| `GER-07` | `cargo deny`, `xtask review-checks`: versão inline fora da raiz e `livekit` sem versão exata | Se a dependência nova é necessária e usa `default-features = false` |
| `GER-09` a `GER-12` | Clippy `large_futures`, `mutex_atomic`, `rc_buffer`, `rc_mutex` e demais lints do workspace | Truncamento em `as`, regras removidas em refactor, constantes nomeadas |
| `CORE-01`, `UI-01` | `cargo deny` (`wrappers`), `xtask review-checks` | Vazamento indireto da semântica do SDK na API pública |
| `CORE-06` | Clippy `await_holding_lock` | Guard escondido em struct, I/O síncrono em `async fn` |
| `CORE-12` | Compilador (`match` exaustivo), `xtask review-checks`: aviso quando `Command`/`Event` muda sem tocar sessão, cliente ou E2E | Tratamento coerente, inclusive na falha e no `--demo` |
| `PROTO-01` | `xtask review-checks`: dependências e I/O em `zenha-protocol` | Validação nas duas pontas (`PROTO-02`) e compatibilidade (`PROTO-03`) |
| `SRV-05`, `TST-04`, `TST-05`, `OPS-03`, `OPS-06` | `xtask review-checks`: `format!` em SQL na mesma linha, `#[ignore]` sem motivo, `:latest` em imagem de terceiros, arquivo proibido no git; Clippy `disallowed-methods` | Demais regras de `SRV-*`, `TST-*` e `OPS-*` |
| `WEB-01`, `WEB-02` | `xtask review-checks`: HTML ou código dinâmico, armazenamento do navegador fora de `store.ts` | Esquema de link, tipo de arquivo, o que é guardado |
| `WEB-03`, `WEB-10` | `tsc`, `bun test` | Limites e tópicos iguais aos do Rust, dependência necessária |

## Não comentar

- Formatação, tipos e lints que as ferramentas já acusaram.
- `Cargo.lock`, `bun.lock` e outros arquivos gerados, salvo dependência nova sem motivo.
- Código legado que o diff não tocou nem agravou.
- Preferência pessoal de estilo fora das regras de `docs/standards/`.
- Sugestão genérica ("adicione mais testes", "considere tratar erros") sem o caso concreto.
