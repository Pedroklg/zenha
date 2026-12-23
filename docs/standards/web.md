# Regras do webapp: React, navegador e paridade com o app (WEB)

Escopo: `web/`. O `web/CLAUDE.md` explica a organização dos arquivos; aqui ficam as regras de review. De [general.md](general.md) valem o idioma, os comentários mínimos, os segredos e as constantes nomeadas (`GER-04`, `GER-05`, `GER-06`, `GER-11`).

## WEB-01: Conteúdo de fora nunca vira HTML, script ou link livre

- Texto de chat, nome, arquivo, webhook e dado do LiveKit entram na tela só como elementos React. Nada de `dangerouslySetInnerHTML`, `innerHTML`, `eval` ou `new Function`.
- Link vindo de fora passa por allowlist de esquema (`https:` e `steam:`) e abre com `rel="noopener noreferrer"`.
- O tipo de um arquivo recebido vem da extensão, por allowlist (`safeMime`), nunca do que o remetente anunciou. SVG e HTML não são exibidos.
- A CSP do servidor é parte da defesa: mudança que peça `unsafe-inline`, `unsafe-eval`, `data:` ou domínio novo é bloqueante até ser justificada.
- **Por quê:** um XSS lê o `localStorage` e leva a conta ([ADR 0004](../adr/0004-web-device-secret-in-local-storage.md)).

## WEB-02: Dados do navegador só em `store.ts`

- Leitura e gravação de `localStorage` ficam em `store.ts`, tolerando dado ausente, inválido ou de versão antiga.
- O segredo do dispositivo, o convite e as chaves de sala são os únicos segredos guardados. O código de recuperação e a senha de sala nunca são.
- Convite e código de vínculo chegam no fragmento da URL e somem dela na leitura. Nunca vão em query string, log ou mensagem de erro.
- Sair ou ser desvinculado apaga a conta e as chaves de sala.

## WEB-03: Mesmo contrato do app nativo

- Tipos, tópicos, atributos e limites repetidos em `web/` têm de bater com `zenha-protocol` e `zenha-core`. Mudou lá, mude aqui no mesmo diff, e vice-versa.
- Tamanho de texto conta caracteres Unicode (`[...text].length`), como `.chars().count()` no Rust.
- `voice/` é porte de `zenha-core/src/audio`: o teste compara com a mesma referência do app.
- Compatibilidade entre versões segue `PROTO-03`.

## WEB-04: Resposta de rede e mensagem de participante são entrada não confiável

- `as Tipo` não valida nada. Campo que decide tamanho, URL, sala ou ação é conferido antes do uso.
- Mensagem de admin (`admin.*`, `rooms.changed`, `webhook`) só vale quando não tem remetente, ou seja, veio do servidor. Apagar mensagem de outro participante é ignorado.
- Arquivo recebido confere o tamanho anunciado, para se passar dele e falha se terminar incompleto.

## WEB-05: Operação assíncrona antiga não mexe no estado novo

- Trocar de sala, sair ou reconectar invalida o que estava em andamento. Depois de cada `await`, confira se a tentativa ainda é a atual antes de alterar estado, tocar som ou publicar mídia.
- Reconexão tem limite de tentativas e espera crescente, e para em erro definitivo (`4xx`, menos `429`). Conta que entrou em outro aparelho não reconecta sozinha.

## WEB-06: Recurso do navegador é liberado

- Trilha de mídia, `AudioContext`, worker, `URL.createObjectURL`, timer e listener têm fechamento em todos os caminhos, inclusive erro e troca de sala.
- Microfone e captura de tela param de verdade (`stop()`), e o indicador do navegador apaga.

## WEB-07: Falha de mídia tem saída

- Permissão negada, aparelho ausente, som bloqueado até um toque e supressão pesada demais têm mensagem em português e um caminho que mantém a chamada.
- Recurso que não existe em celular, Safari ou Firefox é detectado antes de aparecer na tela.

## WEB-08: Estado na `Session`, tela só desenha

- Telas leem a `Session` e chamam seus métodos. `fetch` fica em `api.ts`; sala, mídia e chat, em `session.ts`.
- Erro do servidor é traduzido em `api.ts`; mensagem crua não chega à tela.

## WEB-09: Acessível e usável no celular

- Botão é `button`, campo tem rótulo, ícone sozinho tem `aria-label`, e tudo funciona pelo teclado com foco visível.
- Nada depende só de `hover`, e a tela cabe em celular sem rolagem lateral.

## WEB-10: Dependência nova se justifica

- `web/package.json` só cresce quando a plataforma ou o que já está instalado não resolve. `bun.lock` muda junto.
- Lógica pura nova (texto, áudio, protocolo) ganha teste em `bun test`.
