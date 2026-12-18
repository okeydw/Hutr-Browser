#!/usr/bin/env bash
set -euo pipefail
out=$(realpath -m "$1")
base=$(cd "$(dirname "$0")" && pwd)
[[ $(id -u) == 0 && $(uname -m) == x86_64 ]]
mkdir -p "$out"
if [[ $# == 2 ]]; then
    guest=$(realpath "$2")
else
    guest=$(mktemp -d)/guest
    mmdebstrap --variant=minbase --include=ca-certificates,chromium,chromium-sandbox,fonts-liberation,passwd,linux-image-amd64,xserver-xorg-core,xserver-xorg-video-vesa,xserver-xorg-video-fbdev,xserver-xorg-input-libinput,openbox,x11-utils,x11-xserver-utils,udev,kmod,busybox,iproute2,dbus-x11,dbus-system-bus-common,cpio,util-linux,procps --aptopt="Acquire::Retries 3" trixie "$guest" "deb https://deb.debian.org/debian trixie main" "deb https://security.debian.org/debian-security trixie-security main"
fi
[[ "$guest" != / && -x "$guest/usr/bin/chromium" && -x "$guest/usr/lib/xorg/Xorg" ]]
if findmnt -rn -o TARGET | grep -F "$guest/"; then exit 1; fi
cd "$guest"
if ! grep -q '^hutr:' etc/passwd; then
    chroot . useradd --uid 1000 --create-home --user-group --shell /bin/sh hutr
fi
install -m 755 "$base/vm-init" init
cp boot/vmlinuz-* "$out/vmlinuz"
find . -xdev \( -path './boot' -o -path './var/cache/apt' -o -path './var/lib/apt/lists' -o -path './var/log' -o -path './etc/machine-id' -o -path './etc/resolv.conf' -o -path './etc/hostname' -o -path './etc/hosts' -o -path './usr/lib/modules/*/kernel/drivers/net/wireless' -o -path './usr/lib/modules/*/kernel/drivers/media' \) -prune -o -print0 | cpio --null -o -H newc | gzip -1 > "$out/guest.cpio.gz"
cd "$out"
sha256sum vmlinuz guest.cpio.gz > SHA256SUMS
