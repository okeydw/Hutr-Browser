PATH=/usr/sbin:/usr/bin:/sbin:/bin
export PATH
uid=$(id -u) || exit 10
test "$uid" -ne 0 || exit 10
for tool in containerd runc rootlesskit slirp4netns newuidmap newgidmap unshare; do
    command -v "$tool" >/dev/null || { printf '%s' "$tool"; exit 11; }
done
for part in /usr/bin/python3 /usr/bin/ctr /usr/bin/nsenter /usr/lib/hutr/isolated-session.py /usr/lib/hutr/hutr_containerd.py /usr/lib/hutr/chromium-seccomp.py /usr/lib/hutr/import-isolated-image.py /usr/lib/hutr/hutr_relay.py /usr/lib/hutr/hutr_network.py /usr/lib/hutr/hutr_addons.py /usr/lib/hutr/hutr_preferences.py /usr/lib/hutr/hutr_graphics.py; do
    test -f "$part" && test -r "$part" || exit 16
done
test -r /sys/fs/cgroup/cgroup.controllers || exit 12
user=$(id -un) || exit 10
if [ "${1-}" = wsl ] || [ "${1-}" = lima ]; then
    test "$(cat /proc/1/comm)" = systemd || exit 15
    test "$(systemctl show --property=LoadState --value hutr-containerd.service)" = loaded || exit 15
fi
for ranges in /etc/subuid /etc/subgid; do
    awk -F: -v uid="$uid" -v user="$user" '($1 == user || $1 == uid) && $3 >= 65536 {found=1} END {exit !found}' "$ranges" || exit 13
done
unshare --user --map-root-user -- /bin/true || exit 14
printf 'hutr-rootless-probe-v1'
