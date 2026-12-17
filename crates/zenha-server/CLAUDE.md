# zenha-server

Servidor HTTP (`axum`) que troca código de convite por token do LiveKit, gerencia contas por dispositivo, papéis/membros e guarda as mensagens de chat marcadas como salvas.

- Estado: `Config` e o SQLite (`ZENHA_CHAT_DB`, `store/`). A `Config` é lida de variáveis de ambiente (`ZENHA_INVITE_CODE_HASH` com hash Argon2, ou `ZENHA_INVITE_CODE` em texto com aviso na partida; `ZENHA_REQUIRE_ACCOUNT` opcional, padrão desligado; veja `.env.example`).
- Subcomando `zenha-server hash-password` lê a senha da entrada padrão e imprime o hash PHC sem ler `.env` nem subir o servidor.
- Segredos (`device_secret`, `recovery_code`, tickets, hashes, senhas, JWTs) nunca aparecem em log, `Debug` nem resposta de erro.
- Verifica o código de convite com `verify_password` do Argon2 (quando `ZENHA_INVITE_CODE_HASH` está definido) ou em tempo constante (no fallback em texto).
- Contas por dispositivo (`secrets.rs`, `store/accounts.rs`, `routes/account.rs`): `POST /account/register`, `/account/recover` (código de recuperação Crockford Base32 de 100 bits ou ticket de uso único de 24 h) e `/account/recovery-code`. O banco guarda apenas SHA-256 dos segredos e migra `client_id`s conhecidos de `avatars`, `chat_messages` e `client_reports` na abertura. Sem banco, contas ficam indisponíveis (`503`) e vale só o fluxo antigo.
- Identidade em `/token`, `/personal-hook` e `/admin/login`: com `device_secret`, usa o `user_id` do dispositivo (ignora `client_id` do corpo e atualiza `last_used`/`last_name`); sem ele, aceita `client_id` apenas quando `ZENHA_REQUIRE_ACCOUNT` está desligado. Emite tokens de sala com `identity = user_id` (ou `client_id` legado) e `name = display_name.trim()`, validade curta e permissão só para a sala pedida.
- Papéis e membros (`admins`, `room_moderators`, `room_members`): `/admin/login` aceita `device_secret` + senha (promove a admin global) ou só `device_secret` (se admin ou mod de alguma sala, senão `403`). A autorização de JWTs vinculados a conta consulta o banco a cada pedido (mudanças de papel valem na hora); JWTs legados só por senha ou sem banco seguem como admin global. Membros de sala privada (ou da sala-mãe) entram no `/token` e veem ocupantes no `/rooms` (via header `x-device-secret`) sem `room_key`; acertar a senha no `/rooms/{room}/unlock` ou usar `room_key` válido no `/token` com `device_secret` grava a pessoa como membro.
- Todo handler tem teste com `tower::ServiceExt::oneshot`, sem abrir porta.
- Rotas de chat autenticam pelo JWT da sala (`Authorization: Bearer`); autor vem do token, nunca do corpo.
