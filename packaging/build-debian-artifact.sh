#!/usr/bin/env bash
set -euo pipefail

if (( $# != 3 )); then
    echo "Usage: bash packaging/build-debian-artifact.sh wsl|chromium OUTPUT.tar YYYYMMDDThhmmssZ" >&2
    exit 2
fi

kind=$1
output=$2
snapshot=$3
if [[ $output != *.tar || -e $output || -L $output ]]; then
    echo "Choose a new output file with the .tar extension." >&2
    exit 1
fi
if [[ ! $snapshot =~ ^([0-9]{4})([0-9]{2})([0-9]{2})T([0-9]{2})([0-9]{2})([0-9]{2})Z$ ]]; then
    echo "Expected a UTC snapshot timestamp such as 20261201T000000Z." >&2
    exit 2
fi
timestamp="${BASH_REMATCH[1]}-${BASH_REMATCH[2]}-${BASH_REMATCH[3]} ${BASH_REMATCH[4]}:${BASH_REMATCH[5]}:${BASH_REMATCH[6]}"
SOURCE_DATE_EPOCH=$(date -u -d "$timestamp" +%s)
export SOURCE_DATE_EPOCH LC_ALL=C TZ=UTC

for tool in mmdebstrap dpkg newuidmap newgidmap; do
    command -v "$tool" >/dev/null || { echo "Missing build tool: $tool" >&2; exit 1; }
done
arch=$(dpkg --print-architecture)
case $arch in
    amd64|arm64) ;;
    *) echo "Use a native amd64 or arm64 Linux builder." >&2; exit 1 ;;
esac
keyring=/usr/share/keyrings/debian-archive-keyring.gpg
[[ -r $keyring ]] || { echo "Install the Debian archive keyring on the builder." >&2; exit 1; }

asset_hooks=()
case "$kind" in
    wsl)
        packages=ca-certificates,containerd,runc,rootlesskit,uidmap,util-linux,slirp4netns,passwd,systemd,systemd-sysv,dbus,dbus-user-session,libpam-systemd,python3-minimal,python3,weston,waypipe,iproute2,nftables,libgl1-mesa-dri,libegl-mesa0,libgles2,libgl1
        asset_hooks=(--customize-hook='upload ./hutr-containerd.service /usr/lib/systemd/system/hutr-containerd.service'
                     --customize-hook='upload ./hutr-containerd.toml /etc/hutr/containerd.toml'
                     --customize-hook='chmod 0644 "$1/usr/lib/systemd/system/hutr-containerd.service" "$1/etc/hutr/containerd.toml"')
        packages+=,pipewire-bin,pipewire-pulse,wireplumber,pulseaudio-utils,gstreamer1.0-pipewire,gstreamer1.0-tools,gstreamer1.0-plugins-base,python3-dbus,python3-gi
        for asset in isolated-session.py hutr_containerd.py hutr_graphics.py hutr_network.py hutr_addons.py hutr_preferences.py hutr_relay.py hutr_media.py media-layer.py chromium-seccomp.py import-isolated-image.py start-delegated-runtime.sh; do
            asset_hooks+=("--customize-hook=upload ./$asset /usr/lib/hutr/$asset")
        done
        asset_hooks+=(--customize-hook='chmod 0644 "$1"/usr/lib/hutr/*.py "$1"/usr/lib/hutr/start-delegated-runtime.sh')
        asset_hooks+=(--customize-hook='chroot "$1" python3 -IB /usr/lib/hutr/media-layer.py /usr/lib/hutr/media-layer')
        hook='set -eu
        root=$1
        touch "$root/etc/subuid" "$root/etc/subgid"
        chroot "$root" useradd --uid 1000 --create-home --shell /bin/sh --user-group \
            -K SUB_UID_MIN=100000 -K SUB_UID_MAX=165535 -K SUB_UID_COUNT=65536 \
            -K SUB_GID_MIN=100000 -K SUB_GID_MAX=165535 -K SUB_GID_COUNT=65536 hutr
        grep -Fxq hutr:100000:65536 "$root/etc/subuid"
        grep -Fxq hutr:100000:65536 "$root/etc/subgid"
        printf "%s\n" "[boot]" "systemd=true" "[automount]" "enabled=false" "mountFsTab=false" \
            "[interop]" "enabled=false" "appendWindowsPath=false" "[user]" "default=hutr" > "$root/etc/wsl.conf"
        mkdir -p "$root/etc/systemd/system"
        mkdir -p "$root/etc/hutr" "$root/usr/lib/hutr"
        chmod 0700 "$root/home/hutr"
        ln -sfn /dev/null "$root/etc/systemd/system/containerd.service"
        '
        ;;
    chromium)
        packages=ca-certificates,chromium,chromium-sandbox,fonts-liberation,passwd
        hook='set -eu
            root=$1
            chroot "$root" groupadd --gid 1000 hutr
            chroot "$root" useradd --uid 1000 --gid 1000 --create-home --shell /bin/sh hutr
            chroot "$root" install -d -o hutr -g hutr -m 0700 /home/hutr/profile
            test -x "$root/usr/bin/chromium"
            test -u "$root/usr/lib/chromium/chrome-sandbox"
            test ! -e "$root/usr/bin/containerd"
            test ! -e "$root/usr/sbin/runc"
        '
        ;;
    *) echo "Unknown artifact type: $kind" >&2; exit 2 ;;
esac
partial=$(mktemp -- "$(dirname -- "$output")/.hutr-rootfs.XXXXXXXX")
trap 'rm -f -- "$partial"' EXIT
trap 'exit 1' HUP INT TERM

(
cd -- "$(dirname -- "$0")"
mmdebstrap --mode=unshare --variant=minbase --format=tar --architectures="$arch" \
    --keyring="$keyring" --include="$packages" --customize-hook="$hook" \
    "${asset_hooks[@]}" \
    --customize-hook='rm -f "$1/etc/resolv.conf" "$1/etc/hostname"' trixie - \
    "deb [check-valid-until=no] https://snapshot.debian.org/archive/debian/$snapshot/ trixie main" \
    "deb [check-valid-until=no] https://snapshot.debian.org/archive/debian-security/$snapshot/ trixie-security main"
) > "$partial"

tar -tf "$partial" >/dev/null
if [[ $kind == wsl ]]; then
    ln -T -- "$partial" "$output"
else
    python3 "$(dirname -- "$0")/pack-chromium-oci.py" "$partial" "$output" "$arch" "$snapshot"
fi
sha256sum -- "$output"
