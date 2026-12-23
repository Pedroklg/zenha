# Regras de CI, empacotamento e deploy (OPS)

Complementa [general.md](general.md). Escopo: `.github/workflows/`, `deploy/`, `installer/`, `scripts/`, `xtask/`, `Cargo.toml`, `web/package.json` e `deny.toml`.

## OPS-01: `cargo ci` local é a única barreira automática

- `cargo ci` (`xtask/src/main.rs`) centraliza a verificação, que roda só no PC (não há workflow de build ou teste no GitHub Actions): checagens de fronteira, `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, `bun run check` em `web/` e `cargo deny check` (o workspace no Windows e o `zenha-server` no Linux).
- Dependências em `Cargo.toml` devem respeitar `deny.toml` (licenças permitidas, `wildcards = "deny"`, fontes restritas ao `crates.io` e ao fork fixado do `rust-sdks`, sem advisories não justificados e respeitando `[bans] wrappers`).

## OPS-02: Dockerfile reproduzível (`--locked`) e sem privilégio de root

- `deploy/Dockerfile` compila `zenha-server` com `cargo build --release --locked --package zenha-server` na mesma versão do compilador definida em `rust-toolchain.toml`, e o webapp com `bun install --frozen-lockfile`.
- A imagem final (`debian:stable-slim`) instala apenas `ca-certificates` com `--no-install-recommends`, cria usuário sem privilégio `zenha:zenha` (`10001:10001`, `/usr/sbin/nologin`), ajusta `/var/lib/zenha` e executa sob `USER zenha:zenha`.

## OPS-03: Imagens fixadas e segredos restritos à VM no deploy

- Em `deploy/docker-compose.yml` e `deploy/setup-server.sh`, imagens de infraestrutura (`livekit/livekit-server`, `caddy`) usam tags de versão explícitas, nunca `:latest`. A imagem do próprio Zenha pode usar `:latest`, que segue a última release.
- `deploy/setup-server.sh` leva cópias do `docker-compose.yml` e do `Caddyfile`. Mudou um, mude o outro.
- Segredos de produção residem apenas na VM em `/opt/zenha/.env` e `/opt/zenha/livekit.yaml` com permissão restrita (`0600`).
- Workflows em `.github/workflows/` nunca imprimem segredos em stdout, validam tags antes de interpolar em scripts remotos e validam `/health` após o deploy (`deploy.yml`).

## OPS-04: Segurança de rede e infraestrutura (`deploy/infra/`)

- Na lista de portas de `deploy/infra/modules/host` (usada por todos os provedores), apenas as portas estritamente necessárias (`80/TCP`, `443/TCP`, `7881/TCP`, `7882/UDP`) ficam abertas para a internet; SSH (`22/TCP`) permanece fechado por padrão (`ssh_allowed_cidr = ""`).
- `zenha-server` e a porta HTTP interna do `livekit-server` escutam apenas em loopback na VM, expostos externamente exclusivamente via TLS no Caddy.

## OPS-05: Release validada antes de empacotar

- `scripts/release.cmd X.Y.Z` publica a release do PC: exige estar na `main` limpa, versão igual a `[workspace.package].version` e tag `vX.Y.Z` inexistente, roda `cargo ci` (ou reaproveita a aprovação da mesma árvore), gera instalador e zip (`scripts/package.cmd`, `installer/zenha.iss`), faz push e cria a release com `gh`; a tag dispara `server-image.yml` e depois `deploy.yml`.

## OPS-06: Arquivos proibidos e `.gitignore`

- `.env`, `.env.*` (exceto `.env.example`), `*.tfvars`, `*.tfvars.json`, `*.pem`, `*.key` e `deploy/livekit.prod.yaml` permanecem no `.gitignore`, nunca são lidos nem versionados.

## OPS-07: Instalação e atualização do servidor sem perda

- `deploy/setup-server.sh` pode rodar de novo: mantém chaves, convite, senha de admin, domínio e banco. Só cria segredo que falta.
- Instalação antiga continua funcionando depois da atualização, inclusive com dois domínios e com variáveis de nome antigo.
- Opção nova tem padrão que preserva o comportamento de quem já instalou. Padrão diferente vale só na primeira instalação.
- Segredo criado aparece uma vez na tela, no fim, e nunca em log.
- Script que mexe em servidor para no primeiro erro (`set -euo pipefail`), confere `/health` no fim e diz o que falhou.
