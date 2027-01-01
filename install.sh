#!/bin/sh
# VELO installer for macOS and Linux (VELO-SPEC-040).
#
#   curl -fsSL https://raw.githubusercontent.com/davimurillo/velo/main/install.sh | sh
#
# Environment:
#   VELO_VERSION   version to install, e.g. 0.9.0 (default: latest release)
#   VELO_HOME      installation directory (default: ~/.velo)
#   VELO_BASE_URL  directory URL that holds the archives and SHA256SUMS (mirrors, tests)
#
# It only writes inside VELO_HOME, never uses sudo and never edits your shell profile.
set -eu

err() {
    echo "error: $*" >&2
    exit 1
}

need() {
    command -v "$1" >/dev/null 2>&1 || err "\`$1\` is required to install VELO"
}

detect_target() {
    os=$(uname -s)
    arch=$(uname -m)
    case "$os" in
        Darwin)
            # A shell under Rosetta reports x86_64 on Apple Silicon.
            if [ "$(sysctl -n hw.optional.arm64 2>/dev/null || true)" = 1 ]; then
                arch=arm64
            fi
            os=apple-darwin ;;
        Linux)
            if ! getconf GNU_LIBC_VERSION >/dev/null 2>&1; then
                err "VELO binaries need a glibc-based Linux (Alpine/musl is not supported yet)"
            fi
            os=unknown-linux-gnu ;;
        *) err "unsupported system $os (VELO supports macOS and Linux; on Windows use WSL)" ;;
    esac
    case "$arch" in
        arm64 | aarch64) arch=aarch64 ;;
        x86_64 | amd64) arch=x86_64 ;;
        *) err "unsupported processor $arch" ;;
    esac
    target=$arch-$os
}

sha256() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | cut -d' ' -f1
    else
        shasum -a 256 "$1" | cut -d' ' -f1
    fi
}

main() {
    need curl
    need tar
    command -v sha256sum >/dev/null 2>&1 || need shasum
    detect_target

    releases=https://github.com/davimurillo/velo/releases
    if [ -n "${VELO_BASE_URL:-}" ]; then
        base=$VELO_BASE_URL
    elif [ -n "${VELO_VERSION:-}" ]; then
        base=$releases/download/v${VELO_VERSION#v}
    else
        base=$releases/latest/download
    fi
    home=${VELO_HOME:-$HOME/.velo}
    archive=velo-$target.tar.gz

    mkdir -p "$home"
    # Staged inside VELO_HOME so that the final `mv` is an atomic rename.
    stage=$(mktemp -d "$home/.install.XXXXXX")
    trap 'rm -rf "$stage"' EXIT
    trap 'exit 1' HUP INT TERM

    echo "Downloading VELO for $target..."
    curl -fsSL -o "$stage/$archive" "$base/$archive" ||
        err "cannot download $base/$archive"
    curl -fsSL -o "$stage/SHA256SUMS" "$base/SHA256SUMS" ||
        err "cannot download $base/SHA256SUMS"

    expected=$(awk -v f="$archive" '$2 == f { print $1 }' "$stage/SHA256SUMS")
    [ -n "$expected" ] || err "SHA256SUMS has no entry for $archive"
    [ "$(sha256 "$stage/$archive")" = "$expected" ] ||
        err "checksum mismatch for $archive; nothing was installed"

    tar -xzf "$stage/$archive" -C "$stage"
    new=$stage/velo-$target
    version=$("$new/bin/velo" --version) || err "the downloaded binary does not run on this system"

    mkdir -p "$home/bin" "$home/lib" "$home/libexec" "$home/share/licenses"
    # `velo` goes last: an interrupted upgrade never leaves a new compiler with old parts.
    for file in share/licenses/VELO share/licenses/wasmtime lib/libvelo_rt_ffi.a libexec/wasmtime bin/velo; do
        mv -f "$new/$file" "$home/$file"
    done

    echo "Installed $version in $home"
    case ":$PATH:" in
        *":$home/bin:"*) ;;
        *)
            echo
            echo "Add VELO to your PATH (put this line in ~/.zshrc or ~/.bashrc to keep it):"
            echo
            echo "  export PATH=\"$home/bin:\$PATH\"" ;;
    esac
    echo
    echo "Get started:"
    echo
    echo "  velo new hello && cd hello"
    echo "  velo run"
    echo "  velo test"
}

# Called on the last line so that a truncated download runs nothing.
main "$@"
