# Regras de `zenha-server`: segurança, contas, autenticação e SQLite (SRV)

Complementa [general.md](general.md) e [protocol.md](protocol.md). Escopo: `crates/zenha-server/`.

## SRV-01: Segredos nunca aparecem em logs nem em respostas HTTP

- `Config` implementa `fmt::Debug` manualmente, omitindo códigos, hashes e chaves (`GER-06`).
- `ApiError` retorna apenas mensagens fixas e controladas; erros internos do Argon2, LiveKit ou SQLite ficam só no log (`tracing::error!` / `tracing::warn!`) sem credenciais nem payloads sensíveis.

## SRV-02: Senha digitada por gente usa Argon2; segredo gerado usa hash e tempo constante

- Convite, senha de admin e senha de sala são verificados com Argon2, fora da thread do Tokio e atrás de limite de tentativas.
- Segredo de dispositivo e código de recuperação são gerados com CSPRNG e guardados só como SHA-256. O valor original sai uma única vez, na resposta que o cria.
- Quando `ZENHA_INVITE_CODE_HASH` está configurado, o servidor valida o formato PHC na partida.
- No fallback em texto (`ZENHA_INVITE_CODE`), emite aviso `tracing::warn!` na partida e compara os bytes em tempo constante (`subtle::ConstantTimeEq`), sem vazar tamanho pelo tempo de resposta.

## SRV-03: Emissão de JWT com escopo mínimo e identidade higienizada

- O token emitido em `token::mint` usa como `identity` a conta autenticada pelo segredo do dispositivo (ou o `client_id` validado, no fluxo antigo), `name = display_name.trim()`, `VideoGrants` restrito à sala pedida (`room_join: true`, `room: room.to_owned()`, sem `room_admin` irrestrito) e `ttl` validado (`1..=MAX_TOKEN_TTL_SECS`).

## SRV-04: Rotas de chat autenticadas pelo Bearer JWT; autor vem do token, nunca do body

- Rotas em `/rooms/{room}/chat` autenticam via `authenticate_room`: exigem `Authorization: Bearer <token>`, validam assinatura/expiração, conferem `claims.video.room_join` e `claims.video.room == room` (`403 Forbidden` se divergir) e extraem `sender_id` (`claims.sub`) e `sender_name` (`claims.name`) do token — nunca do body.
- Na exclusão, só o dono da mensagem ou quem modera aquela sala apaga (`403`).

## SRV-05: Acesso ao SQLite via `spawn_blocking`, queries parametrizadas e `Immediate`

- Todo acesso ao `rusqlite::Connection` em `ChatStore` (`store/`) roda dentro de `tokio::task::spawn_blocking` via `self.with_conn(...)`, nunca bloqueando a thread worker do Tokio.
- A conexão usa `busy_timeout`, `journal_mode = WAL` e `synchronous = NORMAL`.
- Toda query SQL usa placeholders posicionais (`?1`, `?2`, `params![...]`), nunca interpolação `format!`. A exceção é nome de tabela ou coluna em migração, e só com `&'static str`.
- Escritas que leem e modificam em sequência usam `TransactionBehavior::Immediate`, e `sent_at_unix_ms` é limitado por `clamp_sent_at`.

## SRV-06: Rate limiting com limite de memória

- Rota que verifica senha ou código, cria conta ou vínculo, grava dado ou recebe upload tem limite por IP, conta ou os dois (`routes/rate_limit.rs`), e limite de tamanho do corpo quando foge do padrão.
- O IP só vem de cabeçalho de proxy quando a conexão é do proxy local.
- Qualquer novo limitador ou cache em memória deve ter teto de chaves e poda determinística testada com tempo injetado (`check_at`).

## SRV-07: Subcomando `hash-password` isolado

- `zenha-server hash-password` lê a senha do `stdin`, valida não vazia e imprime o hash PHC Argon2id sem carregar `.env`, exigir variáveis do servidor ou abrir socket de rede.

## SRV-08: Variáveis de ambiente documentadas e testadas sem tocar o ambiente global

- `Config::from_env` delega para `Config::from_lookup(impl Fn(&str) -> Option<String>)` (`config.rs`), permitindo testar sem `std::env::set_var` (proibido pelo `clippy.toml`).
- Toda variável de ambiente nova deve ser documentada com valor de exemplo seguro em `.env.example`.

## SRV-09: Papel conferido no servidor a cada pedido

- Rota de admin ou moderação passa por `authenticate_global_admin` ou `authenticate_moderation`, que leem os papéis no SQLite a cada pedido. O papel nunca vem do body nem só do JWT.
- Moderador só age nas salas que modera, e o alvo precisa estar nelas. Mover alguém não dá acesso a sala trancada.
- Rota nova ganha teste com anônimo, usuário comum, moderador de outra sala e, se couber, dispositivo desvinculado.

## SRV-10: Vínculo, recuperação e revogação de dispositivos

- Código de vínculo e tíquete de recuperação são de uso único e expiram. Consumir e criar o dispositivo acontecem na mesma transação, e o consumo é o próprio `DELETE ... RETURNING`, para dois pedidos ao mesmo tempo não usarem o mesmo código.
- Código errado, usado e expirado dão a mesma resposta.
- Cada aparelho tem o próprio segredo. Desvincular um apaga o segredo dele, troca o código de recuperação e cancela os vínculos pendentes.
- Só a própria conta, ou o admin, vê ou remove dispositivos.
- Revogação vale no pedido seguinte ao servidor. O JWT de sala já emitido vale até expirar, então mudança que aumente o TTL conta como mudança de segurança.

## SRV-11: Migração do banco repetível e sem perda

- O banco de quem já usa o Zenha abre na versão nova sem passo manual. A migração roda na partida, pode rodar de novo sem efeito e só acrescenta tabela ou coluna.
- Toda mudança de esquema ganha teste que cria o esquema antigo com dados e abre com a versão nova.
- Apagar ou transformar dado existente é bloqueante sem backup automático antes e aprovação explícita.
- O servidor da versão anterior ainda abre o banco migrado, para a pessoa poder voltar.

## SRV-12: Webapp, origem e webhooks

- O webapp é servido na mesma origem da API, com CSP restrita, `nosniff` e `no-referrer`. Arquivo com hash no nome tem cache longo; o resto, `no-cache`.
- As rotas da API têm prioridade sobre os arquivos estáticos, e rota inexistente da API não devolve HTML.
- CORS aberto existe só nas rotas de webhook, que não usam credencial do navegador. Nenhuma outra rota o ganha.
- Webhook do LiveKit confere a assinatura sobre o corpo bruto antes de ler o JSON. `/internal/*` não passa pelo Caddy.
- Conteúdo de webhook é texto de terceiros: tem limite de tamanho e o cliente não confia em link nem em formatação dele.
