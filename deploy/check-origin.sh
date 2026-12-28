#!/usr/bin/env sh
set -eu

# Exercise the local TLS proxy with the public hostname and no CDN or HTTP proxy.
port=${1:-443}
case "$port" in
    *[!0-9]*) echo "usage: $0 [local-https-port]" >&2; exit 2 ;;
esac

origin_curl() {
    if [ -n "${ORIGIN_CLIENT_CERT:-}" ] || [ -n "${ORIGIN_CLIENT_KEY:-}" ]; then
        : "${ORIGIN_CLIENT_CERT:?set both ORIGIN_CLIENT_CERT and ORIGIN_CLIENT_KEY}"
        : "${ORIGIN_CLIENT_KEY:?set both ORIGIN_CLIENT_CERT and ORIGIN_CLIENT_KEY}"
        set -- --cert "$ORIGIN_CLIENT_CERT" --key "$ORIGIN_CLIENT_KEY" "$@"
    fi
    curl --silent --show-error --max-time 15 --noproxy '*' \
        --connect-to "hashavatar.app:443:127.0.0.1:$port" --output /dev/null "$@"
}

check() {
    # GET the entire response: health checks and HEAD can miss proxy body limits.
    result=$(origin_curl --write-out '%{http_code} %{content_type}' \
        "https://hashavatar.app$1")
    case "$result" in
        "200 $2"|"200 $2;"*) printf '%s: %s\n' "$1" "$result" ;;
        *) printf '%s: expected 200 %s, got %s\n' "$1" "$2" "$result" >&2; exit 1 ;;
    esac
}

check /healthz application/json
check / text/html
check /docs/openapi.json application/json
check '/og.png?id=hashavatar.app&tenant=public&kind=monster' image/png

# Check the proxy preserves the redirect, but only fetch the known local target.
avatar='/v1/avatar.webp?id=demo-42&tenant=public&algorithm=sha512&kind=cat&background=themed&accessory=none&color=default&expression=default&shape=square&format=webp&size=1024'
redirect=$(origin_curl --head --write-out '%{http_code} %{redirect_url}' \
    'https://hashavatar.app/v1/avatar?size=1024&id=demo-42')
if [ "$redirect" != "308 https://hashavatar.app$avatar" ]; then
    echo "expected a 308 redirect to the canonical avatar URL" >&2
    exit 1
fi
printf '%s\n' '/v1/avatar: 308 to canonical WebP'
check "$avatar" image/webp
