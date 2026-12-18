import asyncio
import os
import socket
import struct
import subprocess
import sys
from contextlib import ExitStack, contextmanager


HEADER = struct.Struct("!BII")
CHUNK = 32768


def export_listeners(fd, ports):
    with ExitStack() as stack:
        channel = stack.enter_context(socket.socket(fileno=fd))
        handles = []
        for port in ports:
            listener = stack.enter_context(socket.socket())
            listener.bind(("127.0.0.1", int(port)))
            listener.listen(64)
            handles.append(listener.fileno())
        socket.send_fds(channel, [b"1"], handles)


@contextmanager
def listeners(peer, netns, gateway, keeper):
    services = {kind: port for kind, port in ((1, gateway), (2, keeper)) if port is not None}
    if not services:
        yield {}
        return
    if not netns or any(not 1024 <= p <= 65535 for p in services.values()):
        raise ValueError("Invalid session services")
    with ExitStack() as stack:
        parent, child = socket.socketpair()
        stack.enter_context(parent)
        with child:
            subprocess.run(["/usr/bin/nsenter", f"--user=/proc/{peer}/ns/user", "--net=" + netns,
                            "--", "/usr/bin/python3", "-ISB", os.path.abspath(__file__), str(child.fileno()),
                            *map(str, services.values())], pass_fds=(child.fileno(),), check=True,
                           stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, timeout=8)
        _, handles, _, _ = socket.recv_fds(parent, 1, len(services))
        sockets = [stack.enter_context(socket.socket(fileno=fd)) for fd in handles]
        if len(sockets) != len(services):
            raise ValueError("Session service sockets unavailable")
        yield dict(zip(services, sockets))


async def relay(client, sockets, stopping):
    loop = asyncio.get_running_loop()
    host = asyncio.StreamReader()
    pipe, _ = await loop.connect_read_pipe(lambda: asyncio.StreamReaderProtocol(host), os.fdopen(os.dup(0), "rb", 0))
    out, flow = await loop.connect_write_pipe(asyncio.streams.FlowControlMixin, os.fdopen(os.dup(1), "wb", 0))
    host_out = asyncio.StreamWriter(out, flow, None, loop)
    browser = asyncio.StreamReader()
    source, _ = await loop.connect_read_pipe(lambda: asyncio.StreamReaderProtocol(browser), client.stdout)
    dest, drain = await loop.connect_write_pipe(asyncio.streams.FlowControlMixin, client.stdin)
    browser_in = asyncio.StreamWriter(dest, drain, None, loop)
    clients = {}
    servers = []
    sequence = 0

    async def send(kind, index, block=b""):
        host_out.write(HEADER.pack(kind, index, len(block)) + block)
        await host_out.drain()

    async def accept(kind, reader, writer):
        nonlocal sequence
        if len(clients) >= 128:
            writer.close()
            return
        sequence += 1
        index = sequence
        clients[index] = writer
        try:
            await send(kind, index)
            while block := await reader.read(CHUNK):
                await send(0, index, block)
        except ConnectionError:
            pass
        finally:
            writer.close()
            if clients.pop(index, None) is not None and not host_out.is_closing():
                await send(3, index)

    async def receive():
        while True:
            kind, index, size = HEADER.unpack(await host.readexactly(HEADER.size))
            if kind == 3 and index and size == 0:
                writer = clients.pop(index, None)
                if writer:
                    writer.close()
                continue
            if kind != 0 or not 1 <= size <= CHUNK:
                raise ValueError("Invalid session frame")
            data = await host.readexactly(size)
            if not index:
                browser_in.write(data)
                await browser_in.drain()
            elif writer := clients.get(index):
                try:
                    writer.write(data)
                    if writer.transport.get_write_buffer_size() >= 256 * 1024:
                        await asyncio.wait_for(writer.drain(), timeout=3)
                except (ConnectionError, TimeoutError):
                    writer.transport.abort()

    async def events():
        while data := await browser.read(CHUNK):
            await send(0, 0, data)

    async def monitor():
        while client.poll() is None and not stopping():
            await asyncio.sleep(0.15)

    tasks = []
    try:
        host_out.write(b"HUTR-MUX1")
        await host_out.drain()
        for kind, listener in sockets.items():
            server = await asyncio.start_server(lambda r, w, k=kind: accept(k, r, w), sock=listener)
            servers.append(server)
        tasks = [asyncio.create_task(job()) for job in (receive, events, monitor)]
        done, _ = await asyncio.wait(tasks, return_when=asyncio.FIRST_COMPLETED)
        for task in done:
            task.result()
    except (asyncio.IncompleteReadError, BrokenPipeError):
        pass
    finally:
        for server in servers:
            server.close()
        for task in tasks:
            task.cancel()
        for writer in clients.values():
            writer.close()
        pipe.close()
        source.close()
        dest.close()
        out.close()


if __name__ == "__main__":
    export_listeners(int(sys.argv[1]), sys.argv[2:])
