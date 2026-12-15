#!/bin/sh
set -eu

root=/sys/fs/cgroup
if [ "$(id -u)" -eq 0 ] || [ "$(cat /proc/self/cgroup)" != "0::/" ]; then
    echo "Expected an unprivileged process at the root of its delegated cgroup namespace" >&2
    exit 1
fi
while IFS= read -r pid; do
    if [ "$pid" != "$$" ]; then
        echo "The delegated runtime cgroup already contains another process" >&2
        exit 1
    fi
done < "$root/cgroup.procs"

mkdir -p "$root/supervisor"
printf '%s\n' "$$" > "$root/supervisor/cgroup.procs"
printf '%s\n' '+cpu +memory +pids' > "$root/cgroup.subtree_control"
mkdir -p "$root/hutr-isolated"
printf '%s\n' '+cpu +memory +pids' > "$root/hutr-isolated/cgroup.subtree_control"
exec "$@"
