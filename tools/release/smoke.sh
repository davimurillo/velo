#!/bin/sh
# Installs dist/velo-<target>.tar.gz with install.sh into a clean HOME and uses it the way a new
# user would (VELO-SPEC-040). Usage: tools/release/smoke.sh
set -eu

cd "$(dirname "$0")/../.."
repo=$PWD
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

mkdir "$work/dist" "$work/home"
cp dist/velo-*.tar.gz "$work/dist/"
(cd "$work/dist" && shasum -a 256 velo-*.tar.gz > SHA256SUMS)

clean() {
    env -i HOME="$work/home" TMPDIR="$work" VELO_BASE_URL="file://$work/dist" \
        PATH="$work/home/.velo/bin:/usr/bin:/bin:/usr/sbin:/sbin" "$@"
}
expect() {
    printf '%s\n' "$1" | grep -qF "$2" || { echo "FAIL: expected '$2' in:"; echo "$1"; exit 1; }
}

# Twice: the second run is an upgrade over an existing installation.
clean sh "$repo/install.sh"
clean sh "$repo/install.sh" >/dev/null
[ -z "$(find "$work/home/.velo" -name '.install.*')" ] || { echo "FAIL: staging left behind"; exit 1; }

cd "$work"
clean velo new hello
cd hello
expect "$(clean velo doctor)" "/.velo/libexec/wasmtime"
expect "$(clean velo run)" "Hello from hello (VELO)"
expect "$(clean velo test)" "test_exact_decimal_addition ... ok"
expect "$(clean velo run --target native)" "Hello from hello (VELO)"

# A tampered archive must be rejected and must not touch the installation.
before=$(shasum -a 256 "$work/home/.velo/bin/velo")
for f in "$work"/dist/velo-*.tar.gz; do echo tampered >> "$f"; done
if out=$(clean sh "$repo/install.sh" 2>&1); then echo "FAIL: tampered archive accepted"; exit 1; fi
expect "$out" "checksum mismatch"
[ "$before" = "$(shasum -a 256 "$work/home/.velo/bin/velo")" ] || { echo "FAIL: installation changed"; exit 1; }

echo "smoke: OK"
