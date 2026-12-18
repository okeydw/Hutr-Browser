import ipaddress
import json
import os
import select
import subprocess
from contextlib import contextmanager, ExitStack
from pathlib import Path

from hutr_containerd import require


DNS = "10.0.2.3"
BLOCKED = ("0.0.0.0/8", "10.0.0.0/8", "100.64.0.0/10", "127.0.0.0/8", "169.254.0.0/16",
           "172.16.0.0/12", "192.0.0.0/24", "192.0.2.0/24", "192.88.99.0/24", "192.168.0.0/16",
           "198.18.0.0/15", "198.51.100.0/24", "203.0.113.0/24", "224.0.0.0/4", "240.0.0.0/4")


def firewall(addresses):
    deny = set(BLOCKED)
    for link in addresses:
        for item in link["addr_info"]:
            address = ipaddress.IPv4Address(item["local"])
            if address.is_global:
                deny.add(str(address))
    return f"""table inet hutr {{
 chain input {{
  type filter hook input priority filter; policy drop;
  iifname "lo" accept
  ct state established,related accept
 }}
 chain output {{
  type filter hook output priority filter; policy drop;
  oifname "lo" accept
  ip daddr {DNS} udp dport 53 accept
  ip daddr {DNS} tcp dport 53 accept
  ip daddr {{ {', '.join(sorted(deny))} }} drop
  meta nfproto ipv4 tcp dport {{ 80, 443 }} accept
 }}
}}
"""


def close_process(process):
    if process.poll() is None:
        process.terminate()
        try:
            process.wait(timeout=3)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()


def wait_ready(fd, message):
    require(select.select([fd], [], [], 10)[0] and os.read(fd, 1) == b"1", message)


@contextmanager
def web_network(peer, enabled, private=False):
    if not enabled and not private:
        yield None, lambda: False
        return
    require(all(Path(path).is_file() for path in ("/usr/sbin/nft", "/usr/sbin/ip", "/usr/bin/slirp4netns")),
            "Для доступа в интернет установите nftables, iproute2 и slirp4netns в Hutr-Runtime")
    userns = f"/proc/{peer}/ns/user"
    enter = ["/usr/bin/nsenter", "--user=" + userns]
    with ExitStack() as stack:
        holder = stack.enter_context(subprocess.Popen(
            [*enter, "--", "/usr/bin/unshare", "--net", "/bin/sh", "-ec", "printf 1; exec /bin/cat"],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE))
        stack.callback(close_process, holder)
        wait_ready(holder.stdout.fileno(), "Не удалось создать сетевое пространство профиля")
        netns = f"/proc/{holder.pid}/ns/net"
        local = [*enter, "--net=" + netns, "--"]
        if not enabled:
            subprocess.run([*local, "/usr/sbin/ip", "link", "set", "lo", "up"], check=True)
            yield netns, lambda: holder.poll() is not None
            return
        addresses = json.loads(subprocess.check_output(["/usr/sbin/ip", "-j", "-4", "addr", "show"]))
        subprocess.run([*local, "/usr/sbin/nft", "-f", "-"], input=firewall(addresses), text=True, check=True)
        with ExitStack() as ready:
            read, write = os.pipe()
            ready.callback(os.close, read)
            with os.fdopen(write, "wb"):
                forward = stack.enter_context(subprocess.Popen([
                    *enter, "--", "/usr/bin/slirp4netns", "--configure", "--disable-host-loopback",
                    "--enable-sandbox", "--enable-seccomp", "--netns-type=path", "--exit-fd=0",
                    "--ready-fd=" + str(write), netns, "tap0"], pass_fds=(write,),
                    stdin=subprocess.PIPE, stdout=subprocess.DEVNULL))
                stack.callback(close_process, forward)
            wait_ready(read, "Не удалось настроить сеть контейнера")
        subprocess.run([*local, "/usr/sbin/ip", "link", "set", "dev", "tap0", "addrgenmode", "none"], check=True)
        subprocess.run([*local, "/usr/sbin/ip", "-6", "addr", "flush", "dev", "tap0", "scope", "link"], check=True)
        yield netns, lambda: holder.poll() is not None or forward.poll() is not None
