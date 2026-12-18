import argparse
import json
import os
from pathlib import Path
import shutil
import statistics
import subprocess
import tempfile
import time
from urllib.parse import quote

HTML = '<html><body><script>document.body.innerText="HUTR"+"_"+(1001*991)</script></body></html>'
URL = 'data:text/html,' + quote(HTML, safe='')
MARK = b'<body>HUTR_991991</body>'
FLAGS = ['--headless', '--no-first-run', '--no-default-browser-check', '--disable-background-networking',
         '--disable-sync', '--disable-gpu', '--disable-dev-shm-usage', '--dump-dom']


def initramfs(guest, target):
    commands = [
        '#!/bin/sh', 'export PATH=/usr/sbin:/usr/bin:/sbin:/bin LANG=C.UTF-8',
        'mount -t proc proc /proc', 'mount -t sysfs sys /sys', 'mount -t devtmpfs dev /dev',
        'mkdir -p /dev/pts /dev/shm /run/user/1000 /run/dbus', 'mount -t devpts devpts /dev/pts',
        'mount -t tmpfs -o nosuid,nodev,size=256M tmpfs /dev/shm',
        'chown 1000:1000 /run/user/1000', 'chmod 700 /run/user/1000',
        'exec >/dev/ttyS0 2>&1', 'echo HUTR_INIT', 'hostname hutr',
        'echo "127.0.0.1 localhost hutr" > /etc/hosts', 'dbus-uuidgen --ensure',
        'dbus-daemon --system --fork', 'ip link set lo up',
        'echo HUTR_BROWSER_START',
        "runuser -u hutr -- env HOME=/home/hutr XDG_RUNTIME_DIR=/run/user/1000 /usr/bin/chromium "
        + " ".join(FLAGS) + " --user-data-dir=/home/hutr/test '" + URL + "'",
        'echo HUTR_FINISHED', 'busybox poweroff -f', 'exec sleep infinity', ''
    ]
    script = '\n'.join(commands).encode()
    with target.open('wb') as out, (guest / 'guest.cpio.gz').open('rb') as f:
        shutil.copyfileobj(f, out, length=1024**2)
        def entry(name, content, mode):
            out.write(bytes(-out.tell() % 4))
            fields = (1,mode,0,0,1,0,len(content),0,0,0,0,len(name)+1,0)
            out.write(('070701' + ''.join(f'{v:08x}' for v in fields) + name + '\0').encode())
            out.write(bytes(-out.tell() % 4))
            out.write(content)
            out.write(bytes(-out.tell() % 4))
        entry('bench',script,0o100755)
        entry('TRAILER!!!',b'',0)
        out.write(bytes(-out.tell() % 512))


def run(command, work, name, limit):
    log = work / (name + '.log')
    result = {}
    with log.open('wb') as output, log.open('rb') as stream:
        start = time.perf_counter()
        proc = subprocess.Popen(command, stdin=subprocess.DEVNULL, stdout=output, stderr=subprocess.STDOUT,
                                cwd=work, creationflags=getattr(subprocess,'CREATE_NO_WINDOW',0))
        data = b''
        try:
            while time.perf_counter() - start < limit:
                ended = proc.poll() is not None
                data += stream.read()
                elapsed = round(time.perf_counter()-start,3)
                for marker, key in [(b'HUTR_INIT','init'), (b'HUTR_BROWSER_START','browser'), (MARK,'ready')]:
                    if marker in data:
                        result.setdefault(key,elapsed)
                if 'ready' in result or ended or b'HUTR_FINISHED' in data:
                    break
                time.sleep(.005)
            if 'ready' not in result:
                result.update(error=data[-700:].decode(errors='replace'),returncode=proc.poll(),elapsed=elapsed)
        finally:
            if proc.poll() is None:
                try:
                    proc.wait(timeout=1)
                except subprocess.TimeoutExpired:
                    proc.kill()
                    proc.wait()
    return result


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--qemu',type=Path)
    parser.add_argument('--guest',type=Path)
    parser.add_argument('--chrome',type=Path)
    parser.add_argument('--podman-image',default='localhost/hutr-isolation-bench:1216')
    parser.add_argument('--wsl-podman',action='store_true')
    parser.add_argument('--out',type=Path,required=True)
    parser.add_argument('--rounds',type=int,default=5)
    parser.add_argument('--modes',nargs='+',default=['native','q35','microvm'])
    parser.add_argument('--memory',type=int,default=4096)
    parser.add_argument('--bios')
    parser.add_argument('--machine')
    parser.add_argument('--accel')
    parser.add_argument('--reuse',action='store_true')
    parser.add_argument('--timeout',type=int,default=55)
    args=parser.parse_args()
    work=args.out.absolute()
    work.mkdir(parents=True,exist_ok=True)
    initrd=work/'bench.cpio.gz'
    if args.guest and not args.reuse:
        initramfs(args.guest,initrd)
    results={name:[] for name in args.modes}
    for i in range(args.rounds):
        for name in args.modes[::1 if i%2==0 else -1]:
            if results[name] and 'ready' not in results[name][-1]:
                continue
            with tempfile.TemporaryDirectory(dir=work) as profile:
                if name=='native':
                    cmd=[str(args.chrome.resolve()),*FLAGS,'--user-data-dir='+profile,URL]
                elif name=='podman':
                    cmd=['podman','--cgroup-manager=cgroupfs','run','--rm','--pull=never',
                         '--network=none','--read-only','--security-opt=no-new-privileges',
                         '--user=1000:1000','--env=HOME=/tmp','--tmpfs=/tmp:rw,nosuid,nodev,noexec,size=384m,mode=1777',
                         '--pids-limit=512']
                    if args.wsl_podman:
                        cmd=['wsl.exe','-d','Hutr-Build','-u','hutrbuild','--cd','/home/hutrbuild','--']+cmd
                    cmd.extend([args.podman_image,'/usr/bin/chromium',*FLAGS,
                                '--user-data-dir=/tmp/test',URL])
                else:
                    cmd=[str(args.qemu.resolve()),'-machine',args.machine or name,'-accel',args.accel or ('whpx' if os.name=='nt' else 'kvm'),
                         '-nodefaults','-no-user-config','-no-reboot','-monitor','none','-serial','stdio',
                         '-display','none','-kernel',str(args.guest.resolve()/'vmlinuz'),'-initrd',str(initrd),
                         '-append','console=ttyS0 quiet loglevel=3 panic=1 rdinit=/bench',
                         '-nic','none','-m',str(args.memory),'-smp','2']
                    if os.name=='nt':
                        cmd.extend(['-L',str(args.qemu.resolve().parent/'share')])
                    if args.bios:
                        cmd.extend(['-bios',args.bios])
                result=run(cmd,work,f'{name}-{i}',args.timeout)
                print(i,name,result,flush=True)
                results[name].append(result)
                (work/'results.json').write_text(json.dumps(results,indent=2))
    for name,rows in results.items():
        times=[r['ready'] for r in rows if 'ready' in r]
        if times:
            print(name,len(times),min(times),statistics.median(times),max(times))
    if any(len([r for r in rows if 'ready' in r]) != args.rounds for rows in results.values()):
        raise SystemExit(1)


if __name__=='__main__':
    main()
