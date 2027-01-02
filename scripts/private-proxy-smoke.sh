#!/usr/bin/env bash
# Real authenticated TLS ingress with a network-isolated, offline application.
# Dummy credentials and in-memory DB only. Never points to a running instance.
set -euo pipefail
image=${1:?tested application image required}
# Pin the public nginx image that passed the ingress regression (1.30.9).
# An operator can supply another reviewed digest for a separate verification.
proxy_image=${PRIVATE_PROXY_TEST_IMAGE:-nginx@sha256:83cc137be6094da4a311e2882a048eb15d463ff06250f4c05dd611d27468bdce}
repo=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d)
backend_id=''
proxy_id=''
back_net=''
front_net=''
cleanup() {
  [ -z "$proxy_id" ] || docker rm -f "$proxy_id" >/dev/null 2>&1 || true
  [ -z "$backend_id" ] || docker rm -f "$backend_id" >/dev/null 2>&1 || true
  [ -z "$front_net" ] || docker network rm "$front_net" >/dev/null 2>&1 || true
  [ -z "$back_net" ] || docker network rm "$back_net" >/dev/null 2>&1 || true
  rm -rf "$work"
}
trap cleanup EXIT
name='control-room.example.test'
# Both the password and cert in this test are invented disposable artefacts.
password='invented-local-owner-only-test'
openssl req -x509 -newkey rsa:2048 -nodes -days 1 -subj "/CN=$name" \
    -addext "subjectAltName=DNS:$name" -keyout "$work/tls.key" \
    -out "$work/tls.crt" >/dev/null 2>&1
printf 'owner:%s\n' "$(openssl passwd -apr1 "$password")" > "$work/htpasswd"
chmod 755 "$work"
chmod 644 "$work/tls.crt" "$work/htpasswd"
chmod 600 "$work/tls.key"
if ! docker image inspect "$proxy_image" >/dev/null 2>&1; then
  docker pull "$proxy_image" >/dev/null
fi
suffix=$(basename "$work" | tr '[:upper:]' '[:lower:]' | tr -cd '[:alnum:]')
back_net=$(docker network create --internal "cr-proxy-back-$suffix")
front_net=$(docker network create "cr-proxy-front-$suffix")
# No published backend port. Even the test's dummy upstream secrets remain
# runtime values, not image config, logs or responses. Offline means no fetch.
backend_id=$(docker run -d --network "$back_net" --network-alias control-room \
  -e CONTROL_ROOM_PRIVATE_LIVE_ALLOW_REMOTE=1 -e CONTROL_ROOM_OFFLINE=1 \
  -e CONTROL_ROOM_DATABASE= \
  -e ENTSOE=INVENTED_PROXY_TEST_ENTSOE -e REBASE_GRID=INVENTED_PROXY_TEST_GRID \
  -e FINGRID=INVENTED_PROXY_TEST_FINGRID -e EPIAS_USERNAME=INVENTED_PROXY_TEST_USER \
  -e EPIAS_PASSWORD=INVENTED_PROXY_TEST_PASS "$image")
[[ -z $(docker port "$backend_id") ]]
[[ $(docker network inspect -f '{{.Internal}}' "$back_net") == true ]]
# Connect the proxy to both networks before starting it, so upstream DNS is
# available when nginx parses its config. Publish on loopback only for tests.
proxy_id=$(docker create --network "$front_net" -p 127.0.0.1::8443 \
  --mount "type=bind,source=$work,target=/run/control-room-proxy,readonly" \
  --mount "type=bind,source=$repo/docs/examples/private-proxy.nginx.conf,target=/etc/nginx/nginx.conf,readonly" \
  --entrypoint nginx "$proxy_image" -g 'daemon off;')
docker network connect "$back_net" "$proxy_id"
docker start "$proxy_id" >/dev/null
port=$(docker port "$proxy_id" 8443/tcp | cut -d: -f2)
url="https://$name:$port"
# TLS is validated against the temporary cert; never use -k.
fetch() {
    curl --noproxy '*' --silent --show-error --connect-timeout 2 --max-time 10 \
      --cacert "$work/tls.crt" --resolve "$name:$port:127.0.0.1" \
      -H "Host: ${TEST_HOST:-$name}" -D "$work/headers" -o "$work/body" \
      -w '%{http_code}' "$@"
}
for _ in $(seq 1 50); do
    if [[ $(fetch "$url/" 2>/dev/null || true) == 401 ]]; then break; fi
    sleep .1
done
check_status() {
    local expected=$1; shift
    local actual
    actual=$(fetch "$@")
    [[ "$actual" == "$expected" ]] || { echo "Expected $expected, got $actual" >&2; exit 1; }
}
private_headers() {
    grep -iEq '^cache-control: no-store[[:space:]]*$' "$work/headers"
    grep -iEq '^referrer-policy: no-referrer[[:space:]]*$' "$work/headers"
    grep -iEq '^cross-origin-resource-policy: same-origin[[:space:]]*$' "$work/headers"
    if grep -qi '^access-control-allow-' "$work/headers" || grep -q 'INVENTED_PROXY_TEST_' "$work/body"; then
        echo 'Unexpected CORS or invented-secret disclosure' >&2; exit 1
    fi
}
# External peer on the ingress-only network cannot reach the backend IP.
backend_ip=$(docker inspect -f "{{(index .NetworkSettings.Networks \"cr-proxy-back-$suffix\").IPAddress}}" "$backend_id")
# First prove wget itself works and the backend is actually serving inside its
# trusted network; the following negative cannot pass due to a missing client.
docker run --rm --network "$back_net" --entrypoint /bin/sh "$proxy_image" \
  -ec 'command -v wget >/dev/null; wget -T 2 -O /dev/null "http://$1:8080/health/ready" >/dev/null 2>&1' sh "$backend_ip"
if docker run --rm --network "$front_net" --entrypoint /bin/sh "$proxy_image" \
  -ec 'wget -T 2 -O /dev/null "http://$1:8080/health/ready" >/dev/null 2>&1' sh "$backend_ip"; then
  echo 'Ingress-only client reached the backend directly' >&2; exit 1
fi
for path in / /health/live /health/ready /api/v1/live/europe /api/v1/live/changes /api/v1/live/data /api/v1/live/coverage '/api/v1/live/zone-history?zone=SE4&at=2026-01-02T00%3A00%3A00Z'; do
    check_status 401 "$url$path"
    check_status 401 -H 'Forwarded: host=localhost;for=127.0.0.1' -H 'X-Forwarded-User: owner' -H 'X-Forwarded-Host: localhost' "$url$path"
done
check_status 401 -u 'owner:invented-wrong' "$url/"
auth=(-u "owner:$password")
TEST_HOST=localhost check_status 421 "${auth[@]}" "$url/api/v1/live/europe"
check_status 403 "${auth[@]}" -H 'Origin: https://evil.invalid' -H 'Sec-Fetch-Site: same-origin' "$url/api/v1/live/europe"
check_status 403 "${auth[@]}" -H 'Origin: null' "$url/api/v1/live/europe"
check_status 403 "${auth[@]}" -H 'Sec-Fetch-Site: cross-site' "$url/api/v1/live/europe"
check_status 403 "${auth[@]}" -H 'Sec-Fetch-Site: same-site' "$url/api/v1/live/europe"
# The executable's real readiness router must survive the middleware merge;
# do not accept a generic liveness body in place of storage readiness.
check_status 200 "${auth[@]}" "$url/health/live"
private_headers
grep -q '"status":"ok"' "$work/body"
check_status 200 "${auth[@]}" "$url/health/ready"
private_headers
python3 - "$work/body" <<'PYHEALTH'
import json, sys
body=json.load(open(sys.argv[1]))
assert body["status"]=="ok" and body["mode"]=="private-live"
assert body["offline"] is True and body["durable"] is False
assert body["storage"]["readable"] is True and body["storage"]["write_enabled"] is False
assert body["failing_sources"] == 0
PYHEALTH
check_status 200 "${auth[@]}" -H "Origin: https://$name" -H 'Sec-Fetch-Site: same-origin' "$url/api/v1/live/europe"
private_headers
check_status 200 "${auth[@]}" -H "Origin: https://$name" "$url/api/v1/live/data"
private_headers
check_status 200 "${auth[@]}" "$url/api/v1/live/coverage"
private_headers
check_status 200 "${auth[@]}" "$url/api/v1/live/zone-history?zone=SE4&at=2026-01-02T00%3A00%3A00Z"
private_headers
# A historical CSV is generated from authorized explorer JSON in the browser,
# not by a separate server export URL. Verify the actual explorer POST surface.
check_status 200 "${auth[@]}" "$url/api/v1/live/data"
private_headers
check_status 200 "${auth[@]}" -H 'Content-Type: application/json' \
  --data '{"ids":[1],"from":0,"to":1,"sort":"start","desc":false,"export":true}' "$url/api/v1/live/data"
private_headers
# All-history pages use the same owner-only guard, without provider reads.
check_status 401 -H 'Content-Type: application/json' --data '{"ids":[1],"desc":true}' "$url/api/v1/live/data/history"
check_status 200 "${auth[@]}" -H 'Content-Type: application/json' --data '{"ids":[1],"desc":true}' "$url/api/v1/live/data/history"
private_headers
# An SSE response is not buffered: await the first data event, then time out.
set +e
fetch "${auth[@]}" --max-time 2 --no-buffer "$url/api/v1/live/changes" > "$work/status" 2>/dev/null
sse_rc=$?
set -e
[[ "$sse_rc" == 28 && $(cat "$work/status") == 200 ]]
grep -q '^data: \[\]' "$work/body"
private_headers
check_status 200 "${auth[@]}" "$url/"
grep -q '<title>Control Room</title>' "$work/body"
asset=$(grep -oE '/assets/[^\"]+\.js' "$work/body" | head -n1)
check_status 401 "$url$asset"
check_status 200 "${auth[@]}" "$url$asset"
grep -iEq '^cache-control: public, max-age=31536000, immutable[[:space:]]*$' "$work/headers"
docker logs "$backend_id" > "$work/backend.log" 2>&1
docker logs "$proxy_id" > "$work/proxy.log" 2>&1
if grep -q 'INVENTED_PROXY_TEST_' "$work/backend.log" || grep -q "$password" "$work/proxy.log"; then
    echo 'Invented credential appeared in application/proxy log' >&2; exit 1
fi
echo 'PASS: owner-only TLS proxy, isolated unpublished backend, Host/Origin/forwarded-header negatives, authorized REST/history/exportable JSON/SSE/static, private headers and dummy-key redaction.'
