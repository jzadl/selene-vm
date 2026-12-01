#!/usr/bin/env bash
# Fetch the real Phase 3 firmware assets from the `bootimg` GitHub Release,
# verify their size and SHA-256 against firmware/MANIFEST.toml, and store them
# under gitignored firmware/<generation>/ directories.
#
# The script never hardcodes a download URL. It asks the GitHub API for the
# exact asset name/URL/digest. For offline development, `--from-local DIR`
# copies and verifies files from a connected-app download directory instead.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
MANIFEST="$ROOT/firmware/MANIFEST.toml"
TAG="bootimg"
REPO="jzadl/selene-vm"
FROM_LOCAL=""
ONLY="all"

usage() {
    cat >&2 <<'EOF'
usage: scripts/fetch-firmware.sh [--generation s|r|all] [--from-local DIR]
  --generation KEY   fetch one generation overlay's assets (default: all)
  --from-local DIR   copy/verify assets from DIR instead of GitHub Releases
EOF
    exit 2
}

while [ "$#" -gt 0 ]; do
    case "$1" in
        --generation) ONLY="${2:-}"; shift 2 ;;
        --from-local) FROM_LOCAL="${2:-}"; shift 2 ;;
        -h|--help) usage ;;
        *) echo "unknown argument: $1" >&2; usage ;;
    esac
done

ASSETS_TSV="$(mktemp)"
EXTRACTED_TSV="$(mktemp)"
trap 'rm -f "$ASSETS_TSV" "$EXTRACTED_TSV"' EXIT
python3 - "$MANIFEST" "$ONLY" "$ASSETS_TSV" "$EXTRACTED_TSV" <<'PY'
import sys, tomllib
from pathlib import Path
manifest = tomllib.loads(Path(sys.argv[1]).read_text())
only = sys.argv[2]
assets, extracted = [], []
for a in manifest.get("assets", []):
    if only not in ("all", a["generation"]):
        continue
    row = [a["generation"], a["file"], str(a["size"]), a["sha256"], a["destination"]]
    if a.get("extracted_from"):
        extracted.append(row)
    else:
        assets.append(row)
for path, rows in ((sys.argv[3], assets), (sys.argv[4], extracted)):
    Path(path).write_text("".join("\t".join(r) + "\n" for r in rows))
PY

mkdir -p firmware/tmp firmware/s firmware/r

verify() {
    local path="$1" expected="$2" size="$3"
    [ -f "$path" ] || { echo "missing file: $path" >&2; return 1; }
    # Portable verification via Python (works on GNU and BSD/macOS).
    # Portable verification (GNU and BSD/macOS compatible).
    python3 - "$path" "$expected" "$size" <<'PY'
import hashlib, sys
from pathlib import Path
path, expected, size = sys.argv[1], sys.argv[2], int(sys.argv[3])
data = Path(path).read_bytes()
actual = hashlib.sha256(data).hexdigest()
size_actual = len(data)
if actual != expected:
    print(f"SHA-256 mismatch for {path}: expected {expected}, got {actual}", file=sys.stderr)
    sys.exit(1)
if size_actual != size:
    print(f"size mismatch for {path}: expected {size}, got {size_actual}", file=sys.stderr)
    sys.exit(1)
print(f"[PASS] verified {path} ({size} bytes, {expected})")
PY
}

download_asset() {
    local name="$1" dest="$2" expected="$3" size="$4" tmp="firmware/tmp/$name"
    rm -f "$tmp"
    if [ -n "$FROM_LOCAL" ]; then
        cp "$FROM_LOCAL/$name" "$tmp"
    else
        # Exact release asset URL from the API; no guessed URL.
        local url
        url="$(NAME="$name" gh api "repos/$REPO/releases/tags/$TAG" | NAME="$name" python3 -c 'import json,os,sys; d=json.load(sys.stdin); name=os.environ["NAME"]; matches=[a["browser_download_url"] for a in d.get("assets",[]) if a.get("name")==name]; print(matches[0] if matches else "")')"
        if [ -z "$url" ]; then
            echo "asset $name is missing from release $TAG" >&2
            return 1
        fi
        if command -v gh >/dev/null 2>&1; then
            if ! gh release download "$TAG" --repo "$REPO" --dir firmware/tmp --pattern "$name" --clobber >/dev/null 2>&1; then
                curl -L --fail --silent --show-error "$url" -o "$tmp"
            fi
        else
            curl -L --fail --silent --show-error "$url" -o "$tmp"
        fi
    fi
    verify "$tmp" "$expected" "$size"
    mkdir -p "$(dirname "$dest")"
    cp "$tmp" "$dest"
}

while IFS=$'\t' read -r gen name size expected dest; do
    [ -n "$gen" ] || continue
    download_asset "$name" "$dest" "$expected" "$size"
    echo "[PASS] generation $gen asset ready: $dest"
done < "$ASSETS_TSV"

# If the R zip was fetched, extract its single boot.img and verify the checked-in
# manifest SHA. The extracted file itself is not a release asset.
if [ -f firmware/r/12.5.12.0.RKUCNXM_boot.img.zip ] && [ "$ONLY" != "s" ]; then
    unzip -o -q firmware/r/12.5.12.0.RKUCNXM_boot.img.zip -d firmware/r
fi

while IFS=$'\t' read -r gen name size expected dest; do
    [ -n "$gen" ] || continue
    if [ -n "$FROM_LOCAL" ] && [ -f "$FROM_LOCAL/$name" ] && [ ! -f "$dest" ]; then
        cp "$FROM_LOCAL/$name" "$dest"
    fi
    if [ -f "$dest" ]; then
        verify "$dest" "$expected" "$size"
        echo "[PASS] generation $gen extracted asset ready: $dest"
    else
        echo "[SKIP] generation $gen extracted asset $dest was not produced"
    fi
done < "$EXTRACTED_TSV"

echo "[PASS] firmware fetch complete; binaries are gitignored and never committed"
