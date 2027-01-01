#!/usr/bin/env python3
"""Only a reviewed, exact public source archive may enter the public cache.

Changing a pinned build policy file intentionally disables cache reuse/export
until the new Dockerfile/context policy has been reviewed and repinned. Normal
uncached container builds still proceed. No secret/build argument is allowed
on the cache path; dependency inputs must be published public packages.
"""
import base64
import hashlib
import json
from pathlib import Path
import re
import sys
import tomllib
from urllib.parse import urlparse

ROOT = Path(sys.argv[1])
# These exact files were reviewed against the original exported layer audit.
POLICY = {
    "Dockerfile": "e8c87ec9906c0222d3f5d1a3bcb771162e4eefcda0386640e432a6655aaa1654",
    ".dockerignore": "6d59602a2ebccc34215d73478057798fb226623fe79a15dc41c49923ac7e8c82",
    # Cargo source replacement can keep a public lockfile URL while fetching
    # elsewhere; only the reviewed offline SQLx configuration is allowed.
    ".cargo/config.toml": "c67a1e6ce1784f6337fbd7dfc62cbc40eadaa9c8b4a4b5179fd699ba94fd38f7",
    "scripts/third-party-notices.sh": "85b5f5aff2403c431994b80bcaf32213f71e6573ec879d8aabf4e41c01717a1b",
}


def require(ok):
    if not ok:
        raise ValueError("unapproved public-cache input")


def check():
    require(ROOT.is_dir() and not ROOT.is_symlink())
    require(not any(p.is_symlink() for p in ROOT.rglob("*")))
    for file, digest in POLICY.items():
        require(hashlib.sha256((ROOT / file).read_bytes()).hexdigest() == digest)
    cargo = tomllib.loads((ROOT / "Cargo.lock").read_text())
    projects = 0
    for p in cargo["package"]:
        if "source" not in p:
            require(p["name"] == "control-room")
            projects += 1
        else:
            require(p["source"] == "registry+https://github.com/rust-lang/crates.io-index")
            require(re.fullmatch(r"[0-9a-f]{64}", p["checksum"]))
    require(projects == 1)
    # The reviewed frontend commands have no root install/lifecycle hooks.
    # Dependencies may change, but not the commands run by npm ci/check/build.
    scripts = json.loads((ROOT / "frontend/package.json").read_text())["scripts"]
    require(scripts == {
        "dev": "vite --host 127.0.0.1",
        "arrows": "vite --config arrow-editor/vite.config.ts",
        "check": "svelte-check --tsconfig ./tsconfig.json",
        "build": "vite build",
        "format": "node format-ui.mjs --write",
        "format:check": "node format-ui.mjs --check",
    })
    npm = json.loads((ROOT / "frontend/package-lock.json").read_text())
    for path, p in npm["packages"].items():
        if path == "":
            require(p["name"] == "control-room-frontend")
            continue
        url = urlparse(p["resolved"])
        require(url.scheme == "https" and url.netloc == "registry.npmjs.org" and not url.query and not url.fragment)
        require(not p.get("link"))
        alg, b64 = p["integrity"].split("-", 1)
        require(alg == "sha512" and len(base64.b64decode(b64, validate=True)) == 64)


try:
    check()
except (OSError, ValueError, KeyError, TypeError) as error:
    # Never print an untrusted URL/path/value or exception containing credentials.
    print("Public-cache policy not verified; build without public registry cache.", file=sys.stderr)
    sys.exit(1)
print("Public-cache context passes reviewed build policy and public dependency checks.")
