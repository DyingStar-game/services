#!/usr/bin/env bash
# Run npc-client against the local k3d cluster's NPC gateway, in one go:
#   1. reaches the gateway (kubectl port-forward, unless it already answers);
#   2. makes a gateway key with a staff account (Keycloak), once: it is kept in
#      npc-client.env beside the binary and reused the next times;
#   3. starts npc-client.
#
#   scripts/npc-client-local.sh [--new] [-- <npc-client args…>]
#
#   --new      forget the kept key and make another one
#
# Environment (all optional):
#   NPC_CLIENT       the binary                          (default ./npc-client)
#   KC_URL           realm of the dev Keycloak           (default http://auth.dyingstar.local/realms/dyingstar)
#   KC_USER, KC_PASSWORD   a staff account (realm role admin or supervisor); asked if unset
#   NPC_LABEL        the key's label                     (default local-$USER)
#   NPC_MAX_NPCS     how many NPCs it may declare        (default 5)
#   NPC_SERVICES     grants, JSON                        (default social and economie, write)
#   NPC_NAMESPACE    namespace of service-npc            (default dyingstar)
#   NPC_GATEWAY_PORT local port of the gateway           (default 9400)
#   NPC_ROLES, NPC_POPULATION, LLM_*   passed to the client as they are
# Needs: curl, python3, kubectl (unless the gateway already answers on the port).
set -euo pipefail

client="${NPC_CLIENT:-./npc-client}"
kc="${KC_URL:-http://auth.dyingstar.local/realms/dyingstar}"
ns="${NPC_NAMESPACE:-dyingstar}"
port="${NPC_GATEWAY_PORT:-9400}"
label="${NPC_LABEL:-local-${USER:-dev}}"
max="${NPC_MAX_NPCS:-5}"
services="${NPC_SERVICES:-{\"social\":\"write\",\"economie\":\"write\"}}"
settings=npc-client.env
api="http://127.0.0.1:$port"
url="ws://127.0.0.1:$port/gateway/control"

fresh=0
[[ "${1:-}" == --new ]] && { fresh=1; shift; }
[[ "${1:-}" == -- ]] && shift
[[ -x "$client" ]] || { echo "no binary at $client (NPC_CLIENT=…)" >&2; exit 1; }

pf=
trap '[[ -n "$pf" ]] && kill "$pf" 2>/dev/null || true' EXIT

# 1. The gateway.
if ! curl -fsS -m 2 "$api/healthz" >/dev/null 2>&1; then
    command -v kubectl >/dev/null || { echo "nothing answers on $api and kubectl is missing" >&2; exit 1; }
    echo "→ port-forward service-npc → $api"
    kubectl -n "$ns" port-forward svc/service-npc "$port:9400" >/dev/null 2>&1 &
    pf=$!
    for _ in $(seq 1 20); do
        curl -fsS -m 1 "$api/healthz" >/dev/null 2>&1 && break
        kill -0 "$pf" 2>/dev/null || { echo "port-forward stopped: is service-npc deployed in $ns?" >&2; exit 1; }
        sleep 0.5
    done
    curl -fsS -m 2 "$api/healthz" >/dev/null || { echo "the gateway does not answer on $api" >&2; exit 1; }
fi

# 2. The key.
key=
if [[ $fresh == 0 && -f "$settings" ]]; then
    key=$(sed -n 's/^NPC_GATEWAY_KEY=//p' "$settings" | head -n1)
    [[ -n "$key" ]] && echo "→ key kept in $settings"
fi
if [[ -z "$key" ]]; then
    user="${KC_USER:-}"
    [[ -n "$user" ]] || read -r -p "staff account (role admin or supervisor): " user
    pass="${KC_PASSWORD:-}"
    [[ -n "$pass" ]] || { read -r -s -p "password: " pass; echo; }
    echo "→ token from $kc"
    answer=$(curl -sS -m 10 -X POST "$kc/protocol/openid-connect/token" \
        -d grant_type=password -d client_id=dyingstar-dev \
        --data-urlencode "username=$user" --data-urlencode "password=$pass") \
        || { echo "Keycloak does not answer at $kc (hosts entry for auth.dyingstar.local?)" >&2; exit 1; }
    token=$(printf '%s' "$answer" | python3 -c 'import json,sys; print(json.load(sys.stdin).get("access_token",""))')
    [[ -n "$token" ]] || { echo "no token: $answer" >&2; exit 1; }
    echo "→ gateway key «$label» ($max NPCs)"
    body=$(python3 -c 'import json,sys; print(json.dumps({"label":sys.argv[1],"maxNpcs":int(sys.argv[2]),"vehicles":True,"services":json.loads(sys.argv[3])}))' "$label" "$max" "$services")
    made=$(curl -sS -m 10 -X POST "$api/api/admin/gateway-tokens" \
        -H "Authorization: Bearer $token" -H 'Content-Type: application/json' -d "$body")
    key=$(printf '%s' "$made" | python3 -c 'import json,sys; print(json.load(sys.stdin).get("key",""))' 2>/dev/null || true)
    [[ -n "$key" ]] || { echo "key refused (needs the admin or supervisor role): $made" >&2; exit 1; }
    ( umask 077; printf 'NPC_GATEWAY_URL=%s\nNPC_GATEWAY_KEY=%s\n' "$url" "$key" > "$settings" )
    echo "→ key kept in $settings (shown this once by the gateway)"
fi

# 3. The client (its settings file gives it the address and the key).
echo "→ npc-client: Studio on http://localhost:9500"
export NPC_GATEWAY_URL="$url" NPC_GATEWAY_KEY="$key"
"$client" run "$@"
