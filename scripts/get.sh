#!/usr/bin/env bash
# kuadrat one-line installer: download a release, verify it, install it.
#
#   curl -fsSL https://raw.githubusercontent.com/rifkyputra/kuadrat/main/scripts/get.sh | sudo bash
#   curl -fsSL …/get.sh | sudo KUADRAT_VERSION=v0.4.0 bash     # pin a version
#
# Downloads the static binary for this machine's architecture plus the
# SHA256SUMS manifest, checks the hash, then hands off to the bundled
# scripts/install.sh — the same install/upgrade path as a source checkout.
# Re-running it is the upgrade.
set -euo pipefail

REPO=rifkyputra/kuadrat
VERSION="${KUADRAT_VERSION:-latest}"

[ "$(id -u)" -eq 0 ] || { echo "FATAL: run as root (pipe into 'sudo bash')"; exit 1; }
[ "$(uname -s)" = Linux ] || { echo "FATAL: kuadrat runs on Linux only"; exit 1; }
command -v curl >/dev/null || { echo "FATAL: curl not found"; exit 1; }

case "$(uname -m)" in
  x86_64 | amd64) TARGET=x86_64-unknown-linux-musl ;;
  aarch64 | arm64) TARGET=aarch64-unknown-linux-musl ;;
  *) echo "FATAL: unsupported architecture $(uname -m) — build from source"; exit 1 ;;
esac

if [ "$VERSION" = latest ]; then
  BASE="https://github.com/$REPO/releases/latest/download"
else
  BASE="https://github.com/$REPO/releases/download/$VERSION"
fi

ASSET="kuadrat-$TARGET.tar.gz"
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT

echo "downloading $ASSET ($VERSION)…"
curl -fsSL "$BASE/$ASSET" -o "$TMP/$ASSET"
curl -fsSL "$BASE/SHA256SUMS" -o "$TMP/SHA256SUMS"
(cd "$TMP" && grep " $ASSET\$" SHA256SUMS | sha256sum -c --quiet -) \
  || { echo "FATAL: checksum mismatch for $ASSET"; exit 1; }

tar -C "$TMP" -xzf "$TMP/$ASSET"
DIR="$TMP/kuadrat-$TARGET"
bash "$DIR/install.sh" "$DIR/kuadrat" "$DIR/kuadrat.service"
