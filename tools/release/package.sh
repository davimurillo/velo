#!/bin/sh
# Builds the binary distribution for one target: dist/velo-<target>.tar.gz (VELO-SPEC-040).
# Usage: tools/release/package.sh <target>
set -eu

WASMTIME_VERSION=52.0.1

target=${1:?usage: package.sh <target>}
case "$target" in
    aarch64-apple-darwin)
        wasmtime_platform=aarch64-macos
        wasmtime_sha=3b4db97627b6f58737f9fda994a861a49a38044382eaf357625233361fa57ef3 ;;
    x86_64-apple-darwin)
        wasmtime_platform=x86_64-macos
        wasmtime_sha=cbd8df41601b1a0dd9cd38909b53e70fb00b4fcacbd93bb1308d4f00643dac1f ;;
    aarch64-unknown-linux-gnu)
        wasmtime_platform=aarch64-linux
        wasmtime_sha=58149ae79333e859908004dfeeac34648bf47b69a82e255a7971693365f829ca ;;
    x86_64-unknown-linux-gnu)
        wasmtime_platform=x86_64-linux
        wasmtime_sha=d9ba28a44c5eef07c6ca9290264433087895a601aef48ba7ea37d92922fdca9b ;;
    *) echo "error: unsupported target $target" >&2; exit 1 ;;
esac

cd "$(dirname "$0")/../.."
export MACOSX_DEPLOYMENT_TARGET=11.0
cargo build --release --locked --target "$target" --bin velo
cargo build --release --locked --target "$target" -p velo-rt-ffi

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

name=wasmtime-v$WASMTIME_VERSION-$wasmtime_platform
curl --proto '=https' --tlsv1.2 -fsSL -o "$work/$name.tar.xz" \
    "https://github.com/bytecodealliance/wasmtime/releases/download/v$WASMTIME_VERSION/$name.tar.xz"
echo "$wasmtime_sha  $work/$name.tar.xz" | shasum -a 256 -c - >/dev/null
tar -xJf "$work/$name.tar.xz" -C "$work"

root=$work/velo-$target
mkdir -p "$root/bin" "$root/lib" "$root/libexec" "$root/share/licenses"
cp "target/$target/release/velo" "$root/bin/velo"
cp "target/$target/release/libvelo_rt_ffi.a" "$root/lib/"
cp "$work/$name/wasmtime" "$root/libexec/wasmtime"
cp LICENSE "$root/share/licenses/VELO"
cp "$work/$name/LICENSE" "$root/share/licenses/wasmtime"
chmod 755 "$root/bin/velo" "$root/libexec/wasmtime"

mkdir -p dist
COPYFILE_DISABLE=1 tar -czf "dist/velo-$target.tar.gz" -C "$work" "velo-$target"
echo "dist/velo-$target.tar.gz"
