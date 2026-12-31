#!/usr/bin/env bash
# kuadrat G4b deploy acceptance. Needs root (system Quadlet units):
#   sudo bash scripts/deploy-acceptance.sh
# Build the binary first (as your normal user):
#   PATH=$HOME/.cargo/bin:$PATH cargo build --release

set -uo pipefail

BIN=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)/target/release/kuadrat
APP=g4bdemo
SLUG=g4bdemo
UNIT=kuadrat-${SLUG}
SECRET=g4bdemo-secret
WORK=$(mktemp -d)

pass=0; fail=0
ok()  { echo "  PASS  $1"; pass=$((pass+1)); }
bad() { echo "  FAIL  $1"; fail=$((fail+1)); }
cleanup() {
  "$BIN" remove "$APP" >/dev/null 2>&1
  podman secret rm "$SECRET" >/dev/null 2>&1
  podman images --format '{{.Repository}}:{{.Tag}}' | grep "^localhost/kuadrat-${SLUG}:" | xargs -r podman rmi -f >/dev/null 2>&1
  rm -rf "$WORK"
  systemctl daemon-reload
}
trap cleanup EXIT

[ -x "$BIN" ] || { echo "FATAL: $BIN not found — build it as your user first"; exit 1; }
[ "$(id -u)" -eq 0 ] || { echo "FATAL: run as root (sudo) — system Quadlet units need it"; exit 1; }

echo "kuadrat G4b deploy acceptance"
echo "podman : $(podman --version 2>/dev/null || echo MISSING)"

# A fixture repo: a working app that stays up, plus a kuadrat.json. It traps TERM
# because PID 1 ignores it otherwise, which costs 10 seconds on every stop.
mkdir -p "$WORK/$APP"
cat > "$WORK/$APP/Containerfile" <<'EOF'
FROM docker.io/library/alpine:3
COPY content /content
CMD ["sh", "-c", "trap 'exit 0' TERM; echo v1 up; sleep 3600 & wait"]
EOF
echo one > "$WORK/$APP/content"
printf one | "$BIN" secret set "$SECRET" >/dev/null
cat > "$WORK/$APP/kuadrat.json" <<'EOF'
{"name":"g4bdemo","image":"","command":null,"env":[],"ports":[],"volumes":[],
 "secrets":["g4bdemo-secret"],"memory_max":"128M","health_cmd":null,"restart_policy":"Always","route":null}
EOF
git -C "$WORK/$APP" init -q
git -C "$WORK/$APP" -c user.email=t@t -c user.name=t add -A
git -C "$WORK/$APP" -c user.email=t@t -c user.name=t commit -qm v1

echo "== deploy v1"
OUT=$("$BIN" deploy "$APP" "$WORK/$APP" 2>&1); echo "$OUT"
echo "$OUT" | grep -q 'Done' && ok "deploy v1 -> Done" || bad "deploy v1 did not reach Done"
systemctl is-active --quiet "$UNIT" && ok "v1 unit active" || bad "v1 unit not active"

echo "== redeploy with nothing changed leaves the container alone"
CID=$(podman inspect --format '{{.Id}}' "$UNIT")
"$BIN" deploy "$APP" "$WORK/$APP" 2>&1 | grep -q 'Done' && ok "unchanged redeploy -> Done" || bad "unchanged redeploy did not reach Done"
[ "$(podman inspect --format '{{.Id}}' "$UNIT")" = "$CID" ] && ok "same container still running" || bad "an unchanged redeploy replaced the container"

echo "== a change that leaves the commit alone still reaches the container"
echo two > "$WORK/$APP/content"
"$BIN" deploy "$APP" "$WORK/$APP" 2>&1 | grep -q 'Done' && ok "uncommitted edit -> Done" || bad "uncommitted edit did not reach Done"
[ "$(podman exec "$UNIT" cat /content)" = two ] && ok "the new file is running" || bad "Done, but the old image is still running"
printf two | "$BIN" secret set "$SECRET" >/dev/null
"$BIN" deploy "$APP" "$WORK/$APP" 2>&1 | grep -q 'Done' && ok "rotated secret -> Done" || bad "rotated secret did not reach Done"
[ "$(podman exec "$UNIT" cat "/run/secrets/$SECRET")" = two ] && ok "the new secret is in use" || bad "Done, but the old secret is still in use"

echo "== old images are removed, the newest three are kept"
echo three > "$WORK/$APP/content"; "$BIN" deploy "$APP" "$WORK/$APP" >/dev/null 2>&1
OLDEST=$(podman images --no-trunc --sort created --format '{{.ID}} {{.Repository}}' | grep " localhost/kuadrat-${SLUG}$" | tail -n1 | cut -d' ' -f1)
echo four > "$WORK/$APP/content"; OUT4=$("$BIN" deploy "$APP" "$WORK/$APP" 2>&1); echo "$OUT4"
COUNT=$(podman images --no-trunc --format '{{.ID}} {{.Repository}}' | grep " localhost/kuadrat-${SLUG}$" | sort -u | wc -l)
[ "$COUNT" = 3 ] && ok "three images left after four builds" || bad "$COUNT images left, expected 3"
podman image exists "$OLDEST" && bad "the oldest image is still there" || ok "the oldest image is gone"
[ "$(podman exec "$UNIT" cat /content)" = four ] && ok "the newest version is running" || bad "the newest version is not running"

echo "== an app that crashes after start is rolled back"
GOOD=$(podman inspect --format '{{.Image}}' "$UNIT")
cp "$WORK/$APP/Containerfile" "$WORK/Containerfile.good"
sed -i 's/sleep 3600 & wait/sleep 3; exit 1/' "$WORK/$APP/Containerfile"
OUTC=$("$BIN" deploy "$APP" "$WORK/$APP" 2>&1); echo "$OUTC"
echo "$OUTC" | grep -q 'RolledBack' && ok "crash loop -> RolledBack" || bad "crash loop was not rolled back"
[ "$(podman inspect --format '{{.Image}}' "$UNIT")" = "$GOOD" ] && ok "the previous image is running again" || bad "rollback did not restore the previous image"
cp "$WORK/Containerfile.good" "$WORK/$APP/Containerfile"

echo "== deploy a broken commit (bad Containerfile) and expect rollback"
cat > "$WORK/$APP/Containerfile" <<'EOF'
FROM docker.io/library/alpine:3
RUN exit 1
EOF
git -C "$WORK/$APP" -c user.email=t@t -c user.name=t commit -aqm broken
OUT2=$("$BIN" deploy "$APP" "$WORK/$APP" 2>&1); echo "$OUT2"
echo "$OUT2" | grep -qE 'RolledBack|Failed' && ok "broken deploy did not report Done" || bad "broken deploy unexpectedly reported Done"
# The v1 unit must still be present and active after the failed deploy.
systemctl is-active --quiet "$UNIT" && ok "v1 still active after the failed deploy" || bad "v1 was lost by the failed deploy"

echo "== remove"
"$BIN" remove "$APP" >/dev/null 2>&1
systemctl is-active --quiet "$UNIT" && bad "unit still active after remove" || ok "unit stopped after remove"

echo "== RESULT"
echo "  passed: $pass    failed: $fail"
[ $fail -eq 0 ] && echo "  G4B DEPLOY ACCEPTANCE: PASS" || echo "  G4B DEPLOY ACCEPTANCE: FAIL"
exit $fail
