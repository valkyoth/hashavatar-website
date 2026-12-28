#!/usr/bin/env sh
set -eu

ROOT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
TMP_DIR=$(mktemp -d "${TMPDIR:-/tmp}/hashavatar-website-smoke.XXXXXX")
KEEP_LOGS=${HASHAVATAR_WEBSITE_SMOKE_KEEP_LOGS:-0}
BUILD_RELEASE=${HASHAVATAR_WEBSITE_SMOKE_RELEASE:-0}
HASHAVATAR_WEBSITE_PID=

cleanup() {
    status=$?

    if [ -n "$HASHAVATAR_WEBSITE_PID" ]; then
        kill "$HASHAVATAR_WEBSITE_PID" 2>/dev/null || true
        sleep 0.2
        if kill -0 "$HASHAVATAR_WEBSITE_PID" 2>/dev/null; then
            kill -9 "$HASHAVATAR_WEBSITE_PID" 2>/dev/null || true
        fi
        wait "$HASHAVATAR_WEBSITE_PID" 2>/dev/null || true
    fi

    if [ "$KEEP_LOGS" = "1" ] || [ "$status" -ne 0 ]; then
        echo "local smoke artifacts kept in $TMP_DIR" >&2
    else
        rm -rf "$TMP_DIR"
    fi
}
trap cleanup EXIT INT TERM

cd "$ROOT_DIR"
if [ "$BUILD_RELEASE" = "1" ]; then
    cargo build --locked --quiet --release
    profile=release
else
    cargo build --locked --quiet
    profile=debug
fi

port=$(python3 - <<'PY'
import socket

sock = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
try:
    sock.bind(("127.0.0.1", 0))
    print(sock.getsockname()[1])
finally:
    sock.close()
PY
)

PORT="$port" PUBLIC_WEBSITE_HOST=127.0.0.1 HASHAVATAR_OTLP=disabled \
    "${CARGO_TARGET_DIR:-$ROOT_DIR/target}/$profile/hashavatar-website" > "$TMP_DIR/server.log" 2>&1 &
HASHAVATAR_WEBSITE_PID=$!

attempt=0
while [ "$attempt" -lt 150 ]; do
    status="$(curl -sS -o "$TMP_DIR/health.json" -w '%{http_code}' "http://127.0.0.1:$port/healthz" 2>/dev/null || true)"
    if [ "$status" = "200" ]; then
        break
    fi
    attempt=$((attempt + 1))
    sleep 0.2
done

if [ "${status:-}" != "200" ]; then
    echo "local smoke failed: healthz returned ${status:-no response}" >&2
    exit 1
fi

if [ "$(cat "$TMP_DIR/health.json")" != '{"status":"ok"}' ]; then
    echo "local smoke failed: expected liveness only" >&2
    exit 1
fi

base="http://127.0.0.1:$port"
query='id=cat%40hashavatar.app&tenant=public&algorithm=sha512&kind=cat&background=themed&accessory=glasses&color=gold&expression=happy&shape=circle&format=webp&size=256'
curl -sSf -D "$TMP_DIR/webp.headers" "$base/v1/avatar.webp?$query" \
    -o "$TMP_DIR/avatar.webp"
grep -q '^RIFF' "$TMP_DIR/avatar.webp"
grep -qi '^content-type: image/webp' "$TMP_DIR/webp.headers"
grep -qi '^x-content-type-options: nosniff' "$TMP_DIR/webp.headers"
grep -qi '^x-frame-options: DENY' "$TMP_DIR/webp.headers"
grep -qi '^referrer-policy: no-referrer' "$TMP_DIR/webp.headers"
grep -qi '^cross-origin-resource-policy: cross-origin' "$TMP_DIR/webp.headers"
grep -qi '^content-security-policy:' "$TMP_DIR/webp.headers"
grep -qi '^cache-control: public, max-age=86400' "$TMP_DIR/webp.headers"
grep -qi '^cloudflare-cdn-cache-control: public, max-age=31536000' "$TMP_DIR/webp.headers"
etag=$(awk 'tolower($1) == "etag:" {sub(/\r$/, "", $2); print $2}' "$TMP_DIR/webp.headers")
test -n "$etag"
test "$(curl -sS -H "If-None-Match: $etag" -o /dev/null -w '%{http_code}' "$base/v1/avatar.webp?$query")" = 304
test "$(curl -sSI -H "If-None-Match: $etag" -o "$TMP_DIR/head.headers" -w '%{http_code}' "$base/v1/avatar.webp?$query")" = 304
if grep -qi '^content-length:' "$TMP_DIR/head.headers"; then
    length=$(wc -c < "$TMP_DIR/avatar.webp" | tr -d ' ')
    grep -qi "^content-length: $length[[:space:]]*$" "$TMP_DIR/head.headers"
fi
test "$(curl -sSI -o "$TMP_DIR/alias.headers" -w '%{http_code}' "$base/v1/avatar?$query")" = 308
grep -Fiq "location: /v1/avatar.webp?$query" "$TMP_DIR/alias.headers"
grep -qi '^cache-control: no-store' "$TMP_DIR/alias.headers"
curl -sSfL --max-redirs 1 "$base/v1/avatar?$query" -o "$TMP_DIR/legacy.webp"
cmp "$TMP_DIR/avatar.webp" "$TMP_DIR/legacy.webp"
curl -sSfL --max-redirs 1 "$base/avatar/cat/example/webp" -o "$TMP_DIR/path.webp"
grep -q '^RIFF' "$TMP_DIR/path.webp"
test "$(curl -sS -o /dev/null -w '%{http_code}' "$base/v1/avatar/link")" = 404

curl -sSf -D "$TMP_DIR/og.headers" \
    "http://127.0.0.1:$port/og.png?id=cat%40hashavatar.app&tenant=public&kind=cat" \
    -o "$TMP_DIR/og.png"
test -s "$TMP_DIR/og.png"
grep -qi '^content-type: image/png' "$TMP_DIR/og.headers"
grep -qi '^content-security-policy:' "$TMP_DIR/og.headers"

curl -sSfL --max-redirs 1 \
    "http://127.0.0.1:$port/v1/avatar?id=planet@hashavatar.app&algorithm=sha512&kind=planet&background=themed&accessory=glasses&color=gold&expression=happy&shape=circle&format=webp&size=256" \
    -o "$TMP_DIR/unsupported-accessory.webp"
grep -q '^RIFF' "$TMP_DIR/unsupported-accessory.webp"

curl -sSfL --max-redirs 1 \
    "http://127.0.0.1:$port/v1/avatar?id=wizard@hashavatar.app&algorithm=sha512&kind=wizard&background=starry&color=deep-sea-blue&expression=cool&shape=squircle&format=webp&size=256" \
    -o "$TMP_DIR/starry-background.webp"
grep -q '^RIFF' "$TMP_DIR/starry-background.webp"

bad_format_status="$(
    curl -sS -o "$TMP_DIR/bad-format.txt" -w '%{http_code}' \
        "http://127.0.0.1:$port/v1/avatar?id=cat@hashavatar.app&format=svg"
)"
if [ "$bad_format_status" != "400" ]; then
    echo "local smoke failed: svg format returned $bad_format_status, expected 400" >&2
    exit 1
fi
grep -q 'unsupported avatar format: expected webp' "$TMP_DIR/bad-format.txt"

bad_algorithm_status="$(
    curl -sS -o "$TMP_DIR/bad-algorithm.txt" -w '%{http_code}' \
        "http://127.0.0.1:$port/v1/avatar?id=cat@hashavatar.app&algorithm=blake3&format=webp"
)"
if [ "$bad_algorithm_status" != "400" ]; then
    echo "local smoke failed: blake3 algorithm returned $bad_algorithm_status, expected 400" >&2
    exit 1
fi
grep -q 'unsupported hash algorithm: expected sha512' "$TMP_DIR/bad-algorithm.txt"

bad_style_status="$(
    curl -sS -o "$TMP_DIR/bad-style.txt" -w '%{http_code}' \
        "http://127.0.0.1:$port/v1/avatar?id=cat@hashavatar.app&kind=not-a-kind&format=webp"
)"
if [ "$bad_style_status" != "400" ]; then
    echo "local smoke failed: invalid kind returned $bad_style_status, expected 400" >&2
    exit 1
fi
grep -q 'unsupported avatar kind' "$TMP_DIR/bad-style.txt"

large_body_status="$(
    head -c 4097 /dev/zero | tr '\000' x | curl -sS \
        -H 'content-type: application/json' \
        --data-binary @- \
        -o "$TMP_DIR/large-body.txt" \
        -w '%{http_code}' \
        "http://127.0.0.1:$port/telemetry/click"
)"
if [ "$large_body_status" != "413" ]; then
    echo "local smoke failed: oversized body returned $large_body_status, expected 413" >&2
    exit 1
fi

bad_status="$(
    curl -sS -o "$TMP_DIR/bad-tenant.txt" -w '%{http_code}' \
        "http://127.0.0.1:$port/v1/avatar?id=cat@hashavatar.app&tenant=xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx&format=webp"
)"
if [ "$bad_status" != "400" ]; then
    echo "local smoke failed: oversized tenant returned $bad_status, expected 400" >&2
    exit 1
fi
grep -q 'tenant must be 1-64 ASCII' "$TMP_DIR/bad-tenant.txt"

echo "local smoke: ok"
