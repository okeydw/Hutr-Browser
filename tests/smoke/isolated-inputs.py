import asyncio
import importlib.util
import secrets
import sys
from pathlib import Path


spec = importlib.util.spec_from_file_location("media", Path(sys.argv[1]) / "hutr_media.py")
media = importlib.util.module_from_spec(spec)
spec.loader.exec_module(media)


async def check():
    source = media.Inputs()
    token = secrets.token_hex(32)
    async with await asyncio.start_server(source.accept, "127.0.0.1", 0) as server:
        port = server.sockets[0].getsockname()[1]
        source.config = {"token": token, "port": port}

        async def submit(path, body, origin=media.ORIGIN, key=token, host=f"127.0.0.1:{port}"):
            reader, writer = await asyncio.open_connection("127.0.0.1", port)
            try:
                writer.write((f"POST /{path} HTTP/1.1\r\nHost: {host}\r\nOrigin: {origin}\r\nAuthorization: Bearer {key}\r\n"
                              f"Content-Length: {len(body)}\r\n\r\n").encode() + body)
                await writer.drain()
                return (await reader.readline()).startswith(b"HTTP/1.1 204")
            except ConnectionResetError:
                return False
            finally:
                writer.close()

        audio = b"A" * len(media.SILENCE)
        video = b"B" * len(media.BLACK)
        assert not await submit("audio", audio, "https://example.test")
        assert not await submit("audio", audio, key=secrets.token_hex(32))
        assert not await submit("audio", audio, host="example.test")
        assert not await submit("audio", b"")
        assert not await submit("unknown", audio)
        assert not source.pending
        for _ in range(8):
            assert await submit("audio", audio)
        assert source.pending == audio * 3
        assert await submit("video", video)
        assert source.video == video
        assert not await submit("stop", b"", key="")
        assert source.video == video
        assert await submit("stop", b"")
        assert source.video == media.BLACK and not source.pending
        print("Input authorization, buffer limit and stop OK")


asyncio.run(check())
