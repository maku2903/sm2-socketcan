#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
source scripts/platform
while read -r os kernel manager headers; do
    package_plan "$os" "$kernel" linux-zen
    [[ ${plan[0]} == "$manager" && " ${plan[*]} " == *" $headers "* ]]
    if [[ $os == ubuntu || $os == linuxmint ]]; then
        [[ " ${plan[*]} " == *" linux-lib-rust-$kernel "* ]]
    fi
    echo "$os package plan OK"
done <<'CASES'
debian 6.12-amd64 apt-get linux-headers-6.12-amd64
ubuntu 7.0-generic apt-get linux-headers-7.0-generic
linuxmint 6.8-generic apt-get linux-headers-6.8-generic
opensuse-tumbleweed 7.3.8-1-default zypper kernel-default-devel
arch 7.3.8-zen pacman linux-zen-headers
fedora 7.2.fc45 dnf kernel-devel-7.2.fc45
CASES
if package_plan unknown k || package_plan arch k ../fake; then exit 1; fi
mokutil() { echo "$mock"; }
for mock in 'SecureBoot enabled' 'SecureBoot disabled' unknown; do
    [[ $(secure_boot) == "${mock##* }" ]]
done
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT
reject() {
    if kernel/compiler "$tmp" >"$tmp/log" 2>&1; then exit 1; fi
    grep -F "$1" "$tmp/log"
}
reject 'Missing kernel config'
touch "$tmp/.config"
reject CONFIG_RUST
printf 'CONFIG_%s=y\n' RUST USB CAN CAN_DEV CAN_RAW >"$tmp/.config"
reject libkernel.rmeta
mkdir "$tmp/rust"
touch "$tmp/rust/libkernel.rmeta"
echo 'CONFIG_RUSTC_VERSION_TEXT="rustc test"' >>"$tmp/.config"
reject 'matching system compiler'
printf '#!/bin/sh\necho rustc test\n' >"$tmp/compiler"
chmod +x "$tmp/compiler"
[[ $(kernel/compiler "$tmp" "$tmp/compiler") == "$tmp/compiler" ]]
if ./install.sh --check --migrate || ./install.sh --unknown; then exit 1; fi
for f in install.sh uninstall.sh scripts/* kernel/compiler; do bash -n "$f"; done
