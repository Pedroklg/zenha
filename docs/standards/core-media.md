# Regras de `zenha-core`: LiveKit, `unsafe`, mídia e Tokio (CORE)

Complementa [general.md](general.md). Escopo: `crates/zenha-core/`.

## CORE-01: Isolamento absoluto do SDK LiveKit e `libwebrtc`

- `zenha-core` é a **única** crate do workspace autorizada a depender de `livekit` e `libwebrtc`.
- Nenhum tipo, trait, erro ou re-export de `livekit::*` ou `libwebrtc::*` aparece na API pública de `zenha-core`. Ela usa só `Command`, `Event`, `SessionError` e os tipos de domínio próprios.

## CORE-02: Conferência da assinatura do SDK na versão fixada

- Antes de chamar métodos de `livekit` ou `libwebrtc`, confira a assinatura real nos fontes da versão fixada no `Cargo.lock` (em `~/.cargo/registry/src/` ou, para o fork, `~/.cargo/git/checkouts/`).
- Erros do SDK nunca chegam crus à UI: passam por `sanitize_error` ou viram variantes de `SessionError`.

## CORE-03: `unsafe` restrito, mínimo e documentado com `SAFETY:`

- Todo `unsafe` exige:
  1. escopo mínimo: só a chamada FFI/Win32, nunca a função inteira;
  2. `#[expect(unsafe_code, reason = "...")]` no item. O atributo no módulo inteiro só cabe em módulo que é todo FFI, como `gpu_share`;
  3. comentário `// SAFETY:` logo acima, provando ponteiros, handles, tamanhos, lifetimes e thread, mesmo com janela fechada ou aparelho removido.
- Recurso do sistema (handle, COM, memória do `CoTaskMem`, ponteiro de C) pertence a um tipo com `Drop`. Liberação manual no fim da função vaza no primeiro `?`.
- Callback do Windows ou do C não deixa pânico atravessar a fronteira e não usa dado que já pode ter sido solto.
- Conversões de buffer em Rust puro usam indexação verificada (`chunks_exact`, `get`).
- **No review:** mudança em código seguro que altera uma invariante citada num `SAFETY:` conta como mudança no `unsafe`.

## CORE-04: Código de Windows isolado em `#[cfg(windows)]` e COM por thread

- Módulos que dependem do Windows ficam atrás de `#[cfg(windows)]`, mantendo `zenha-core` compilável e testável com `NoMediaBackend`.
- Toda thread que usa COM inicializa na própria thread com um guard que desfaz no `Drop` (`ComGuard` no áudio, `Runtime` na GPU). Tipo preso à thread não é `Send`.

## CORE-05: Captura atrás de `FrameSource` e descarte de atraso

- Capturadores de tela e janela implementam `FrameSource`.
- Quadro atrasado nunca forma fila: o `Pacer` pula slots perdidos sem rajada, e o `FrameSlot` guarda só o quadro mais recente.
- Captura de áudio com excesso descarta os quadros mais antigos, sempre em múltiplos de quadro inteiro.
- Antes de converter ou publicar um `BgraFrame`, valide `is_consistent()`.

## CORE-06: Sem bloqueio nem guard síncrono através de `.await`

- Nunca mantenha guard de `std::sync::Mutex` ou `RwLock` vivo através de `.await`: copie o dado num bloco curto ou use `tokio::sync::Mutex`. O Clippy pega o caso direto (`await_holding_lock`); o review confere guard escondido em struct ou retorno de função.
- Nunca chame `std::thread::sleep`, `JoinHandle::join` demorado, I/O pesado ou COM na thread do runtime da sessão.

## CORE-07: Cancelamento limpo em `tokio::select!` e parada de threads em `Drop`

- Todo ramo de `tokio::select!` é seguro ao cancelamento: se o future perdedor for descartado, nada se perde. Future que guarda estado entre iterações fica vivo fora do `select!`.
- Descartar o `JoinHandle` de `spawn_blocking` ou `spawn` não para a tarefa. Quem precisa parar recebe sinal.
- Struct que inicia thread ou tarefa sinaliza a parada no `Drop` e aguarda o encerramento em ordem.
- Resultado de operação antiga (sala anterior, compartilhamento já parado) é ignorado, não aplicado ao estado novo.

## CORE-08: `Mutex` e `RwLock` sem pânico por envenenamento

- Nunca use `.lock().unwrap()` fora de `#[cfg(test)]`. Quando a invariante continua válida, recupere com `.unwrap_or_else(PoisonError::into_inner)`.

## CORE-09: Caminho quente sem alocação, lock disputado nem log por quadro

- No áudio (quadros de 10 ms) e no vídeo (até 120 quadros por segundo), aloque os buffers antes do laço e reutilize. Nada de I/O, espera por lock disputado ou log a cada quadro.
- Mudança que promete desempenho, ou que mexe em captura, encoder, render ou supressão, traz medida antes e depois com [`docs/benchmark/benchmark.ps1`](../benchmark.md) ou diz que falta medir.

## CORE-10: Recebimento de arquivos com sanitização e limites estritos

- Todo arquivo recebido:
  1. valida o tamanho anunciado em `1..=MAX_FILE_BYTES` antes de abrir arquivo, e aborta se o stream passar dele;
  2. tem o nome limpo por `sanitize_file_name` (separadores, `..`, caracteres de controle, nomes reservados do Windows);
  3. respeita o limite de downloads simultâneos;
  4. apaga o arquivo parcial se falhar ou for cancelado.

## CORE-11: `LiveKitBackendOptions::default()` fiel ao cliente real

- Opções sintéticas para o E2E (tom no lugar do microfone, alvo de teste) servem só ao `zenha-e2e`. O padrão mantém sempre o comportamento de produção.

## CORE-12: Comando ou evento novo tratado de ponta a ponta

- O compilador cobra os `match` exaustivos. O review confere o que ele não cobra em variante nova ou alterada de `Command`, `Event` ou método de `MediaBackend`:
  - a sessão trata a variante também fora do estado feliz (sem sala, reconectando);
  - o cliente traduz e mostra o resultado, inclusive a falha;
  - o `--demo` e os dublês de teste simulam o comportamento, não só compilam;
  - o `zenha-e2e` expõe a variante quando ela muda algo entre participantes;
  - o webapp tem o equivalente ou a diferença é intencional (`WEB-03`).

## CORE-13: Transmissão pela GPU recupera ou cai para a CPU

- Falha ao abrir ou perda do dispositivo (driver reiniciado, encoder ausente, monitor removido) vira erro tratado: a transmissão reabre, cai para a CPU com VP9 ou para com aviso. Nunca trava nem fica preta em silêncio.
- Textura, conversor e encoder são do mesmo dispositivo. Troca de tamanho recria os três.
- Comportamento específico de fabricante fica isolado e documentado com a causa medida. Mudança no encoder diz em qual GPU foi testada.

## CORE-14: P2P sempre tem volta para o SFU

- Decisão fica em máquina de estados pura, que recebe o instante e devolve ações; I/O fica no coordenador. Estado novo ganha teste com tempo injetado.
- O espectador só larga o SFU depois do primeiro quadro pelo P2P, e volta a ele em falha, travamento ou fim. A troca não pisca nem duplica áudio.
- Sinal P2P vem de outro participante: valide sessão, remetente, tamanho e quantidade de candidatos.

## CORE-15: Supressão de ruído nunca derruba o microfone

- Se o DPDFNet falhar ou estourar o tempo por quadro, o áudio continua com o RNNoise e o usuário fica sabendo.
- Mudança no modelo, no limiar ou na porta de ruído vale também para `web/src/voice/` e mantém a comparação com a referência.
