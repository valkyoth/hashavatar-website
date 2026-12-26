#!/usr/bin/env sh
set -eu

# Exercise the local TLS proxy with the public hostname and no CDN or HTTP proxy.
port=${1:-443}
case "$port" in
    *[!0-9]*) echo "usage: $0 [local-https-port]" >&2; exit 2 ;;
esac

check() {
    # GET the entire response: health checks and HEAD can miss proxy body limits.
    result=$(curl --silent --show-error --max-time 15 --noproxy '*' \
        --connect-to "hashavatar.app:443:127.0.0.1:$port" \
        --output /dev/null --write-out '%{http_code} %{content_type}' \
        "https://hashavatar.app$1")
    case "$result" in
        "200 $2"|"200 $2;"*) printf '%s: %s\n' "$1" "$result" ;;
        *) printf '%s: expected 200 %s, got %s\n' "$1" "$2" "$result" >&2; exit 1 ;;
    esac
}

check /healthz application/json
check / text/html
check /docs/openapi.json application/json
check /og.png image/png
check '/v1/avatar.webp?id=demo-42&style_version=v2-alpha5&size=1024' image/webp
