#!/bin/bash
set -euo pipefail
export PATH=/usr/sbin:/usr/bin:/sbin:/bin:"$PATH" LC_ALL=C
cd -- "$(dirname -- "$0")"
source scripts/platform
fail() { echo "$*" >&2; exit 1; }
args=()
action=install
for arg in "$@"; do
    case $arg in
        --help|-h) echo "Usage: ./install.sh [--dry-run | --check | [--name] [--migrate]]"; exit ;;
        --dry-run|--check) [[ $action == install ]] || fail "Choose one action"; action=$arg ;;
        --name|--migrate) args+=("$arg") ;;
        *) fail "Unknown option $arg. See ./install.sh --help" ;;
    esac
done
[[ $action == install || ${#args[@]} == 0 ]] || fail "Install options require installation"
[[ $EUID != 0 || $action == --dry-run ]] || fail "Run as a regular user. Installation requests sudo when needed."
source /etc/os-release
k=$(uname -r)
build=/lib/modules/$k/build
base=linux
if [[ -f /lib/modules/$k/pkgbase ]]; then base=$(cat "/lib/modules/$k/pkgbase"); fi
plan=()
package_plan "$ID" "$k" "$base" || echo "No automatic package plan for $ID"
echo "System: $ID $(uname -m), kernel $k, Secure Boot $(secure_boot)"
missing=()
for cmd in dkms make gcc ld modinfo depmod modprobe openssl; do
    command -v "$cmd" >/dev/null || missing+=("$cmd")
done
[[ -x /usr/bin/rustc ]] || compgen -G '/usr/bin/rustc-[0-9]*' >/dev/null || missing+=(rustc)
[[ -r $build/.config ]] || missing+=(kernel-devel)
if [[ ! -r $build/rust/libkernel.rmeta && ( $ID == ubuntu || $ID == linuxmint ) ]]; then
    missing+=("linux-lib-rust-$k")
fi
if [[ ! -x target/tools/bin/bindgen && ! -x /usr/bin/bindgen ]]; then
    command -v cargo >/dev/null || missing+=(cargo)
fi
if ! ldconfig -p 2>/dev/null | grep -E 'libclang(-[0-9]+)?\.so' >/dev/null && [[ -z ${LIBCLANG_PATH:-} ]]; then
    missing+=(libclang)
fi
echo "Missing prerequisites: ${missing[*]:-none detected}"
if [[ $action == --dry-run ]]; then
    if (( ${#plan[@]} )); then echo "Package plan if required: sudo ${plan[*]}"; fi
    kernel/compiler "$build"
    exit
fi
if [[ -r $build/.config ]]; then
    grep -q '^CONFIG_RUST=y' "$build/.config" || fail "Kernel lacks CONFIG_RUST=y. See docs/installation.md"
    [[ -r $build/rust/libkernel.rmeta || $ID == ubuntu || $ID == linuxmint ]] || fail "Missing $build/rust/libkernel.rmeta. See docs/installation.md"
fi
if (( ${#missing[@]} )); then
    (( ${#plan[@]} )) || fail "Install prerequisites manually"
    echo "Package plan: sudo ${plan[*]}"
    [[ $action == install ]] || fail "Install prerequisites before checking"
    read -r -p "Run this package manager command? [y/N] " answer
    [[ $answer == y || $answer == Y ]] || fail "Cancelled"
    sudo "${plan[@]}"
fi
kernel/compiler "$build"
if [[ ! -x target/tools/bin/bindgen && ! -x /usr/bin/bindgen ]]; then
    echo "Building bindgen-cli 0.73.2 in target/tools"
    cargo install --locked --version 0.73.2 --root "$PWD/target/tools" bindgen-cli
fi
scripts/manage check
[[ $action == install ]] || exit 0
sudo ./scripts/manage install "${args[@]}"
case $(secure_boot) in
    enabled) key_hint ;;
    unknown) echo "Verify Secure Boot and module trust before rebooting." ;;
esac
