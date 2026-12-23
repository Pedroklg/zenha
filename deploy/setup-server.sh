#!/usr/bin/env bash
set -euo pipefail

ZENHA_DIR="/opt/zenha"
ENV_FILE="${ZENHA_DIR}/.env"
LIVEKIT_FILE="${ZENHA_DIR}/livekit.yaml"
COMPOSE_FILE="${ZENHA_DIR}/docker-compose.yml"
CADDY_FILE="${ZENHA_DIR}/Caddyfile"
LIVEKIT_IMAGE="livekit/livekit-server:v1.14.0"
DEFAULT_ZENHA_IMAGE="ghcr.io/pedroklg/zenha-token-server:latest"

for arg in "$@"; do
  case "${arg}" in
    TOKEN_DOMAIN=*) TOKEN_DOMAIN="${arg#*=}" ;;
    RTC_DOMAIN=*) RTC_DOMAIN="${arg#*=}" ;;
    ZENHA_IMAGE=*) ZENHA_IMAGE="${arg#*=}" ;;
    ZENHA_INVITE_CODE_HASH=*) ZENHA_INVITE_CODE_HASH="${arg#*=}" ;;
    INVITE_PASSWORD=*) INVITE_PASSWORD="${arg#*=}" ;;
    ZENHA_ADMIN_CODE_HASH=*) ZENHA_ADMIN_CODE_HASH="${arg#*=}" ;;
    ADMIN_PASSWORD=*) ADMIN_PASSWORD="${arg#*=}" ;;
    ZENHA_ROOM_LIST=*) ZENHA_ROOM_LIST="${arg#*=}" ;;
    ZENHA_TOKEN_TTL_SECS=*) ZENHA_TOKEN_TTL_SECS="${arg#*=}" ;;
    NODE_IP=*) NODE_IP="${arg#*=}" ;;
    --token-domain=*) TOKEN_DOMAIN="${arg#*=}" ;;
    --rtc-domain=*) RTC_DOMAIN="${arg#*=}" ;;
    --image=*) ZENHA_IMAGE="${arg#*=}" ;;
    --invite-hash=*) ZENHA_INVITE_CODE_HASH="${arg#*=}" ;;
    --invite-password=*) INVITE_PASSWORD="${arg#*=}" ;;
    --admin-hash=*) ZENHA_ADMIN_CODE_HASH="${arg#*=}" ;;
    --admin-password=*) ADMIN_PASSWORD="${arg#*=}" ;;
    --node-ip=*) NODE_IP="${arg#*=}" ;;
    *)
      echo "Unknown argument: ${arg}" >&2
      echo "Usage: $0 [TOKEN_DOMAIN=...] [RTC_DOMAIN=...] [ZENHA_IMAGE=...] [ZENHA_INVITE_CODE_HASH=...] [INVITE_PASSWORD=...] [ZENHA_ADMIN_CODE_HASH=...] [ADMIN_PASSWORD=...] [NODE_IP=...]" >&2
      exit 1
      ;;
  esac
done

if [[ "${EUID}" -ne 0 ]]; then
  echo "error: setup-server.sh must run as root (use sudo or az vm run-command)" >&2
  exit 1
fi

if command -v cloud-init >/dev/null 2>&1; then
  cloud-init status --wait >/dev/null 2>&1 || true
fi

if ! command -v docker >/dev/null 2>&1; then
  echo "Installing Docker from get.docker.com..."
  curl -fsSL https://get.docker.com | sh
fi

for i in $(seq 1 60); do
  if command -v docker >/dev/null 2>&1 && docker info >/dev/null 2>&1; then
    break
  fi
  if [[ "${i}" -eq 60 ]]; then
    echo "error: docker daemon is not ready" >&2
    exit 1
  fi
  sleep 5
done

cat <<'EOF' >/etc/sysctl.d/60-livekit-udp.conf
net.core.rmem_max = 5000000
net.core.wmem_max = 5000000
EOF
sysctl -q -p /etc/sysctl.d/60-livekit-udp.conf

install -d -m 0750 -o root -g root "${ZENHA_DIR}"

FIRST_RUN=false
if [[ ! -f "${ENV_FILE}" ]]; then
  FIRST_RUN=true
fi

read_existing_env() {
  local key="$1"
  if [[ -f "${ENV_FILE}" ]]; then
    local line
    line="$(grep -E "^(${key}|${key/#ZENHA_/ROOMS_})=" "${ENV_FILE}" | tail -n 1 || true)"
    if [[ -n "${line}" ]]; then
      local val="${line#*=}"
      val="${val#\'}"
      val="${val%\'}"
      val="${val#\"}"
      val="${val%\"}"
      printf '%s' "${val}"
    fi
  fi
}

new_password() {
  od -An -N8 -tx1 /dev/urandom | tr -d ' \n'
}

hash_password() {
  printf '%s\n' "$1" | docker run --rm -i "${ZENHA_IMAGE}" hash-password
}

url_encode() {
  local LC_ALL=C text="$1" char i
  for ((i = 0; i < ${#text}; i++)); do
    char="${text:i:1}"
    case "${char}" in
      [a-zA-Z0-9.~_-]) printf '%s' "${char}" ;;
      *) printf '%%%02X' "$(($(printf '%d' "'${char}") & 255))" ;;
    esac
  done
}

TOKEN_DOMAIN="${TOKEN_DOMAIN:-$(read_existing_env TOKEN_DOMAIN)}"
RTC_DOMAIN="${RTC_DOMAIN:-$(read_existing_env RTC_DOMAIN)}"
ZENHA_IMAGE="${ZENHA_IMAGE:-$(read_existing_env ZENHA_IMAGE)}"
ZENHA_IMAGE="${ZENHA_IMAGE:-${DEFAULT_ZENHA_IMAGE}}"
if [[ -z "${ZENHA_INVITE_CODE_HASH:-}" && -z "${INVITE_PASSWORD:-}" ]]; then
  ZENHA_INVITE_CODE_HASH="$(read_existing_env ZENHA_INVITE_CODE_HASH)"
fi
ZENHA_INVITE_CODE_HASH="${ZENHA_INVITE_CODE_HASH:-}"
if [[ -z "${ZENHA_ADMIN_CODE_HASH:-}" && -z "${ADMIN_PASSWORD:-}" ]]; then
  ZENHA_ADMIN_CODE_HASH="$(read_existing_env ZENHA_ADMIN_CODE_HASH)"
fi
ZENHA_ADMIN_CODE_HASH="${ZENHA_ADMIN_CODE_HASH:-}"
LIVEKIT_API_KEY="${LIVEKIT_API_KEY:-$(read_existing_env LIVEKIT_API_KEY)}"
LIVEKIT_API_SECRET="${LIVEKIT_API_SECRET:-$(read_existing_env LIVEKIT_API_SECRET)}"
ZENHA_ROOM_LIST="${ZENHA_ROOM_LIST:-$(read_existing_env ZENHA_ROOM_LIST)}"
ZENHA_ROOM_LIST="${ZENHA_ROOM_LIST:-geral,jogos,afk}"
ZENHA_TOKEN_TTL_SECS="${ZENHA_TOKEN_TTL_SECS:-$(read_existing_env ZENHA_TOKEN_TTL_SECS)}"
ZENHA_TOKEN_TTL_SECS="${ZENHA_TOKEN_TTL_SECS:-3600}"
ZENHA_REQUIRE_ACCOUNT="${ZENHA_REQUIRE_ACCOUNT:-$(read_existing_env ZENHA_REQUIRE_ACCOUNT)}"
ZENHA_REQUIRE_ACCOUNT="${ZENHA_REQUIRE_ACCOUNT:-${FIRST_RUN}}"
NODE_IP="${NODE_IP:-}"

if [[ -z "${TOKEN_DOMAIN}" ]] && [[ -t 0 ]]; then
  read -r -p "Server domain (e.g. voice.example.com): " TOKEN_DOMAIN
fi

if [[ -z "${TOKEN_DOMAIN}" ]]; then
  echo "error: TOKEN_DOMAIN is required" >&2
  exit 1
fi
if ! getent ahostsv4 "${TOKEN_DOMAIN}" >/dev/null; then
  echo "warning: ${TOKEN_DOMAIN} does not resolve yet; create a DNS A record that points to this machine" >&2
fi

SHOWN_INVITE=""

show_invite() {
  if [[ -n "${SHOWN_INVITE}" ]]; then
    echo "Invite link: https://${TOKEN_DOMAIN}/#senha=$(url_encode "${SHOWN_INVITE}")"
  fi
}

if [[ -z "${ZENHA_INVITE_CODE_HASH}" ]]; then
  if [[ -z "${INVITE_PASSWORD:-}" && -t 0 ]]; then
    read -r -s -p "Invite password (Enter creates one): " INVITE_PASSWORD
    echo >&2
    INVITE_PASSWORD="${INVITE_PASSWORD:-$(new_password)}"
    SHOWN_INVITE="${INVITE_PASSWORD}"
  fi
  if [[ -n "${INVITE_PASSWORD:-}" ]]; then
    ZENHA_INVITE_CODE_HASH="$(hash_password "${INVITE_PASSWORD}")"
  fi
fi

if [[ "${ZENHA_INVITE_CODE_HASH}" != \$argon2* ]]; then
  echo "error: valid ZENHA_INVITE_CODE_HASH (\$argon2id\$...) or INVITE_PASSWORD is required" >&2
  exit 1
fi

if [[ -z "${ZENHA_ADMIN_CODE_HASH}" && -n "${ADMIN_PASSWORD:-}" ]]; then
  ZENHA_ADMIN_CODE_HASH="$(hash_password "${ADMIN_PASSWORD}")"
fi

if [[ -n "${ZENHA_ADMIN_CODE_HASH}" && "${ZENHA_ADMIN_CODE_HASH}" != \$argon2* ]]; then
  echo "error: ZENHA_ADMIN_CODE_HASH must be an Argon2 PHC hash (\$argon2id\$...)" >&2
  exit 1
fi

if [[ -z "${LIVEKIT_API_KEY}" || -z "${LIVEKIT_API_SECRET}" ]]; then
  KEY_OUTPUT="$(docker run --rm "${LIVEKIT_IMAGE}" generate-keys 2>/dev/null || true)"
  LIVEKIT_API_KEY="$(printf '%s\n' "${KEY_OUTPUT}" | awk '/API Key:/ {print $NF}')"
  LIVEKIT_API_SECRET="$(printf '%s\n' "${KEY_OUTPUT}" | awk '/API Secret:/ {print $NF}')"
  if [[ -z "${LIVEKIT_API_KEY}" || -z "${LIVEKIT_API_SECRET}" ]]; then
    LIVEKIT_API_KEY="API$(openssl rand -hex 6)"
    LIVEKIT_API_SECRET="$(openssl rand -base64 36 | tr -d '=+/\n' | cut -c1-40)"
  fi
fi

cat <<'EOF' >"${COMPOSE_FILE}"
services:
  livekit:
    image: livekit/livekit-server:v1.14.0
    command: --config /etc/livekit.yaml
    network_mode: host
    restart: unless-stopped
    volumes:
      - /opt/zenha/livekit.yaml:/etc/livekit.yaml:ro

  token-server:
    image: ${ZENHA_IMAGE:?set ZENHA_IMAGE in /opt/zenha/.env}
    network_mode: host
    restart: unless-stopped
    env_file:
      - /opt/zenha/.env
    environment:
      ZENHA_CHAT_DB: /var/lib/zenha/chat.db
    volumes:
      - zenha_data:/var/lib/zenha
    depends_on:
      - livekit

  caddy:
    image: caddy:2.11.9-alpine
    network_mode: host
    restart: unless-stopped
    env_file:
      - /opt/zenha/.env
    volumes:
      - /opt/zenha/Caddyfile:/etc/caddy/Caddyfile:ro
      - caddy_data:/data
      - caddy_config:/config
    depends_on:
      - livekit
      - token-server

volumes:
  caddy_data:
  caddy_config:
  zenha_data:
EOF
chmod 0644 "${COMPOSE_FILE}"

cat <<'EOF' >"${CADDY_FILE}"
{$TOKEN_DOMAIN} {$RTC_DOMAIN} {
	encode

	@internal path /internal/*
	respond @internal 404

	@livekit path /rtc /rtc/* /twirp/*
	reverse_proxy @livekit 127.0.0.1:7880

	reverse_proxy 127.0.0.1:8787
}
EOF
chmod 0644 "${CADDY_FILE}"

umask 077

if [[ -n "${NODE_IP}" ]]; then
  RTC_IP_CONFIG="$(printf '  use_external_ip: false\n  node_ip: "%s"' "${NODE_IP}")"
else
  RTC_IP_CONFIG="  use_external_ip: true"
fi

cat <<EOF >"${LIVEKIT_FILE}"
port: 7880
rtc:
  tcp_port: 7881
  udp_port: 7882
  flexfec:
    upstream_enabled: true
    downstream_enabled: true
${RTC_IP_CONFIG}
keys:
  ${LIVEKIT_API_KEY}: ${LIVEKIT_API_SECRET}
room:
  auto_create: true
  empty_timeout: 300
logging:
  level: info
webhook:
  api_key: ${LIVEKIT_API_KEY}
  urls:
    - http://127.0.0.1:8787/internal/livekit-webhook
EOF
chmod 0600 "${LIVEKIT_FILE}"
chown root:root "${LIVEKIT_FILE}"

cat <<EOF >"${ENV_FILE}"
ZENHA_IMAGE=${ZENHA_IMAGE}
TOKEN_DOMAIN=${TOKEN_DOMAIN}
RTC_DOMAIN=${RTC_DOMAIN}
ZENHA_BIND_ADDR=127.0.0.1:8787
ZENHA_INVITE_CODE_HASH='${ZENHA_INVITE_CODE_HASH}'
LIVEKIT_URL=wss://${RTC_DOMAIN:-${TOKEN_DOMAIN}}
LIVEKIT_API_URL=http://127.0.0.1:7880
LIVEKIT_API_KEY=${LIVEKIT_API_KEY}
LIVEKIT_API_SECRET=${LIVEKIT_API_SECRET}
ZENHA_TOKEN_TTL_SECS=${ZENHA_TOKEN_TTL_SECS}
ZENHA_ROOM_LIST=${ZENHA_ROOM_LIST}
ZENHA_REQUIRE_ACCOUNT=${ZENHA_REQUIRE_ACCOUNT}
RUST_LOG=info
EOF
if [[ -n "${ZENHA_ADMIN_CODE_HASH}" ]]; then
  printf "ZENHA_ADMIN_CODE_HASH='%s'\n" "${ZENHA_ADMIN_CODE_HASH}" >>"${ENV_FILE}"
fi
chmod 0600 "${ENV_FILE}"
chown root:root "${ENV_FILE}"
trap show_invite EXIT

if command -v ufw >/dev/null 2>&1 && ufw status | grep -q "Status: active"; then
  for port in 80/tcp 443/tcp 7881/tcp 7882/udp; do
    ufw allow "${port}" >/dev/null
  done
  echo "Opened 80/tcp, 443/tcp, 7881/tcp and 7882/udp in ufw"
fi

cd "${ZENHA_DIR}"
docker compose pull
docker compose up -d --remove-orphans

for i in $(seq 1 15); do
  if curl -fsS http://127.0.0.1:8787/health >/dev/null 2>&1; then
    echo "zenha stack is up and token-server health check passed"
    echo
    echo "Open these ports in your provider's firewall: 80/tcp, 443/tcp, 7881/tcp, 7882/udp"
    if [[ "${FIRST_RUN}" == false && -n "${INVITE_PASSWORD:-}" ]]; then
      echo "note: if an admin already changed the invite in the app, that one still applies; change it there"
    fi
    echo "To make an account admin, open Zenha with it once, then run this to list the ids and again with the id at the end:"
    echo "  cd ${ZENHA_DIR} && docker compose exec token-server zenha-server grant-admin"
    exit 0
  fi
  sleep 2
done

echo "error: token-server did not pass local health check on 127.0.0.1:8787" >&2
docker compose ps >&2
exit 1
