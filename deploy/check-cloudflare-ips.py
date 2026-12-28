#!/usr/bin/env python3
"""Compare the opt-in Fluxheim proxy list with Cloudflare. Never edit trust automatically."""

import json
import sys
import tomllib
from ipaddress import ip_network
from pathlib import Path
from urllib.request import urlopen


def main():
    config = Path(__file__).with_name("fluxheim.cloudflare.toml")
    with config.open("rb") as source:
        ranges = tomllib.load(source)["server"]["trusted_proxies"]
    configured = {ip_network(cidr) for cidr in ranges}
    if len(configured) != len(ranges):
        sys.exit("Duplicate Cloudflare range in the Fluxheim configuration.")

    with urlopen("https://api.cloudflare.com/client/v4/ips", timeout=15) as response:
        data = json.load(response)
    if data["success"] is not True:
        sys.exit("Cloudflare did not return a successful address list.")

    published = set()
    for version in (4, 6):
        networks = {ip_network(cidr) for cidr in data["result"][f"ipv{version}_cidrs"]}
        if not networks or any(network.version != version for network in networks):
            sys.exit(f"Unexpected IPv{version} address list from Cloudflare.")
        published.update(networks)

    if configured != published:
        for cidr in sorted(map(str, published - configured)):
            print(f"Missing: {cidr}")
        for cidr in sorted(map(str, configured - published)):
            print(f"No longer listed: {cidr}")
        sys.exit("Review the proxy ranges and origin firewall before deploying.")
    print(f"Fluxheim matches all {len(published)} published Cloudflare ranges.")


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, KeyError, TypeError) as error:
        sys.exit(f"Cannot verify Cloudflare ranges: {error}")
