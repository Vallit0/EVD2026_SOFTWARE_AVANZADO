#!/usr/bin/env bash
# cliente-reportes: un servicio SIN usuario que consume la API.
#
#   1. Pide un token con Client Credentials (client_id + client_secret).
#   2. Lo guarda junto con su hora de vencimiento.
#   3. Cada INTERVALO_SEGUNDOS llama a GET /artistas e imprime un resumen.
#   4. Solo pide token nuevo cuando al actual le quedan menos de
#      MARGEN_RENOVACION_SEGUNDOS. Un token se reutiliza en varias llamadas.
#
# Con accessTokenLifespan=120 en el realm, intervalo 30 y margen 30, se ve
# en los logs: token nuevo, 3 llamadas con el mismo token, token nuevo...
set -u

KEYCLOAK_URL="${KEYCLOAK_URL:-http://localhost:8080}"
REALM="${REALM:-demo-artistas}"
CLIENT_ID="${CLIENT_ID:-artistas-reportes}"
CLIENT_SECRET="${CLIENT_SECRET:?Falta CLIENT_SECRET}"
API_URL="${API_URL:-http://localhost:3000}"
INTERVALO="${INTERVALO_SEGUNDOS:-30}"
MARGEN="${MARGEN_RENOVACION_SEGUNDOS:-30}"

TOKEN_URL="$KEYCLOAK_URL/realms/$REALM/protocol/openid-connect/token"

TOKEN=""
EXPIRA_EN=0          # epoch (segundos) en que vence el token actual
LLAMADAS_CON_TOKEN=0 # cuántas veces se reutilizó el token actual

log() { printf '%s [reportes] %s\n' "$(date '+%H:%M:%S')" "$*"; }

# Decodifica el payload del JWT (solo para mostrarlo en clase; la API es quien valida).
payload_jwt() {
  local p; p=$(printf '%s' "$1" | cut -d. -f2 | tr '_-' '/+')
  case $(( ${#p} % 4 )) in 2) p="$p==";; 3) p="$p=";; esac
  printf '%s' "$p" | base64 -d 2>/dev/null
}

obtener_token() {
  log "pidiendo token nuevo (client_credentials) a $TOKEN_URL"
  local resp
  resp=$(curl -s -S --max-time 10 -X POST "$TOKEN_URL" \
    -H 'Content-Type: application/x-www-form-urlencoded' \
    --data-urlencode 'grant_type=client_credentials' \
    --data-urlencode "client_id=$CLIENT_ID" \
    --data-urlencode "client_secret=$CLIENT_SECRET") || { log "ERROR: Keycloak no respondió"; return 1; }

  local token expires_in
  token=$(printf '%s' "$resp" | jq -r '.access_token // empty')
  expires_in=$(printf '%s' "$resp" | jq -r '.expires_in // empty')
  if [ -z "$token" ]; then
    log "ERROR: Keycloak no entregó token: $(printf '%s' "$resp" | jq -c . 2>/dev/null || printf '%s' "$resp")"
    return 1
  fi

  TOKEN="$token"
  EXPIRA_EN=$(( $(date +%s) + expires_in ))
  LLAMADAS_CON_TOKEN=0
  log "token recibido, vence en ${expires_in}s. iss=$(payload_jwt "$TOKEN" | jq -r .iss) aud=$(payload_jwt "$TOKEN" | jq -c .aud) roles=$(payload_jwt "$TOKEN" | jq -c .realm_access.roles)"
}

token_vigente() {
  [ -n "$TOKEN" ] && [ $(( EXPIRA_EN - $(date +%s) )) -gt "$MARGEN" ]
}

consultar_artistas() {
  local resp code body
  resp=$(curl -s -S --max-time 10 -w '\n%{http_code}' "$API_URL/artistas" \
    -H "Authorization: Bearer $TOKEN") || { log "ERROR: la API no respondió"; return; }
  code=$(printf '%s' "$resp" | tail -n1)
  body=$(printf '%s' "$resp" | sed '$d')
  LLAMADAS_CON_TOKEN=$(( LLAMADAS_CON_TOKEN + 1 ))

  case "$code" in
    200)
      local total nombres
      total=$(printf '%s' "$body" | jq 'length')
      nombres=$(printf '%s' "$body" | jq -r 'map(.nombre) | join(", ")')
      log "GET /artistas -> 200 | $total artistas: $nombres | token reutilizado ${LLAMADAS_CON_TOKEN}x, le quedan $(( EXPIRA_EN - $(date +%s) ))s"
      ;;
    401)
      log "GET /artistas -> 401 | la API rechazó el token: $(printf '%s' "$body" | jq -c . 2>/dev/null). Se pedirá uno nuevo."
      EXPIRA_EN=0
      ;;
    403)
      log "GET /artistas -> 403 | token válido pero sin rol suficiente: $(printf '%s' "$body" | jq -c . 2>/dev/null)"
      ;;
    *)
      log "GET /artistas -> $code | $body"
      ;;
  esac
}

log "arrancando. API=$API_URL  intervalo=${INTERVALO}s  margen de renovación=${MARGEN}s"
while true; do
  if ! token_vigente; then
    obtener_token || { sleep 5; continue; }
  fi
  consultar_artistas
  sleep "$INTERVALO"
done
