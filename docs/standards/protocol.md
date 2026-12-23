# Regras de `zenha-protocol`: contrato JSON e validação (PROTO)

Complementa [general.md](general.md). Escopo: `crates/zenha-protocol/`.

## PROTO-01: Crate enxuta: só `serde` e `thiserror`, sem I/O nem async

- `zenha-protocol` depende apenas de `serde` e `thiserror` em `[dependencies]`, sem acesso a rede, disco ou relógio do sistema.
- Contém apenas estruturas de dados serializáveis, constantes de limite (`MAX_*`) e funções puras de validação.

## PROTO-02: Limites de tamanho (`MAX_*`) centralizados e validados nas duas pontas

- Todo limite de tamanho ou página do protocolo mora em `zenha-protocol`, assim como nomes de tópico, atributo e cabeçalho compartilhados.
- As funções `validate_*` são chamadas tanto no cliente (`zenha-client` / `zenha-core`) antes de enviar quanto no servidor (`zenha-server`) ao receber.

## PROTO-03: Contrato compatível com a versão menor anterior

Cada servidor atualiza no seu tempo, e o app e o webapp também. Servidor e cliente da versão 0.N funcionam com os da 0.(N-1), nos dois sentidos, em voz, chat, arquivos e tela.

- Mudança só acrescenta. Renomear, remover ou mudar o tipo de campo, rota, tópico, atributo ou código de erro é bloqueante, a menos que a versão anterior já não use.
- Campo novo em pedido, resposta ou mensagem entre participantes usa `#[serde(default)]`, e a ausência dele mantém o comportamento antigo. Nada de `deny_unknown_fields`.
- Variante nova de enum quebra quem não a conhece: só vai para quem anunciou suporte, ou o enum tem um caso desconhecido.
- Rota nova que o servidor antigo não tem (`404`) vira recurso indisponível, não erro na entrada da sala.
- Código que só atende a versão anterior diz até qual versão ele fica.
- Atualize `zenha-protocol`, `zenha-core`, `zenha-client`, `zenha-server` e `web/` no mesmo diff.

## PROTO-04: Todo tipo serializável novo ganha teste de round-trip JSON

- Cada struct ou enum adicionado ou alterado em `zenha-protocol` precisa de teste unitário serializando com `serde_json::to_string` e desserializando com `serde_json::from_str`, verificando `assert_eq!` e os campos esperados.
- Tipo alterado ganha também um teste que lê o JSON da versão anterior, escrito à mão no teste.

## PROTO-05: Validação de strings conta caracteres Unicode, apara bordas e proíbe caracteres de controle

- Validações de texto livre (`display_name`, `chat_text`) aplicam `.trim()` antes de checar vazio, medem comprimento por `.chars().count()` (para não penalizar acentos) e rejeitam `char::is_control` (exceto `\n` onde permitido no chat).
- Identificadores (sala, cliente, mensagem) usam allowlist explícita de caracteres ASCII permitidos.
