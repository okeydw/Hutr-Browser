import asyncio
import json
import os
import secrets
import socket
import subprocess
import sys
import threading
import time
from contextlib import ExitStack
from pathlib import Path

import dbus
import dbus.service
from dbus.mainloop.glib import DBusGMainLoop
from gi.repository import GLib


CAMERA = "org.freedesktop.portal.Camera"
DESKTOP = "org.freedesktop.portal.Desktop"
PATH = "/org/freedesktop/portal/desktop"
RUNTIME = Path("/tmp/hutr-media")
ORIGIN = "chrome-extension://cdaajdmmgielmlknbgfafaopffjjinfe"
CONFIG = Path("/home/hutr/session/SearchProvider/media.json")
BLACK = bytes(640 * 360 * 4)
SILENCE = bytes(3840)


class Inputs:
    def __init__(self):
        self.video = BLACK
        self.updated = 0
        self.pending = bytearray()
        self.clients = 0
        self.config = json.loads(CONFIG.read_text()) if CONFIG.is_file() else None

    async def accept(self, reader, writer):
        self.clients += 1
        try:
            if self.clients > 12:
                return
            for _ in range(256):
                async with asyncio.timeout(3):
                    raw = await reader.readuntil(b"\r\n\r\n")
                    line, *fields = raw[:-4].decode("ascii").split("\r\n")
                    method, path, version = line.split()
                    headers = {}
                    for field in fields:
                        key, value = field.split(":", 1)
                        key = key.strip().lower()
                        if key in headers:
                            return
                        headers[key] = value.strip()
                    if (headers.get("origin") != ORIGIN or version != "HTTP/1.1" or
                            headers.get("host") != f"127.0.0.1:{self.config['port']}" or
                            path not in ("/audio", "/video", "/stop") or "transfer-encoding" in headers):
                        return
                    if method == "POST":
                        if not secrets.compare_digest(headers.get("authorization", ""), "Bearer " + self.config["token"]):
                            return
                        size = {"/audio": len(SILENCE), "/video": len(BLACK), "/stop": 0}[path]
                        if headers.get("content-length") != str(size):
                            return
                        data = await reader.readexactly(size)
                        if path == "/audio":
                            self.pending.extend(data)
                            del self.pending[:-len(SILENCE)*3]
                        elif path == "/video":
                            self.video, self.updated = data, time.monotonic()
                        else:
                            self.pending.clear()
                            self.video = BLACK
                    elif method != "OPTIONS" or headers.get("content-length", "0") != "0":
                        return
                    writer.write(("HTTP/1.1 204 No Content\r\nAccess-Control-Allow-Origin: " + ORIGIN +
                                  "\r\nAccess-Control-Allow-Headers: authorization, content-type\r\n"
                                  "Access-Control-Allow-Methods: POST\r\nAccess-Control-Max-Age: 300\r\n"
                                  "Cache-Control: no-store\r\n" +
                                  ("Connection: close\r\n" if _ == 255 else "") + "\r\n").encode())
                    await writer.drain()
        except (ValueError, asyncio.LimitOverrunError, asyncio.IncompleteReadError, OSError):
            pass
        finally:
            self.clients -= 1
            writer.close()

    async def feed(self, camera, microphone):
        if self.config:
            server = await asyncio.start_server(self.accept, "127.0.0.1", self.config["port"], limit=8192)
        next_frame = time.monotonic()
        while True:
            block = self.pending[:len(SILENCE)]
            del self.pending[:len(block)]
            try:
                os.write(microphone, block or SILENCE)
            except BlockingIOError:
                self.pending.clear()
            frame = self.video if time.monotonic() - self.updated < 0.6 else BLACK
            await asyncio.to_thread(camera.stdin.write, frame)
            next_frame = max(time.monotonic(), next_frame + 0.04)
            await asyncio.sleep(next_frame - time.monotonic())


class Camera(dbus.service.Object):
    @dbus.service.method(dbus.PROPERTIES_IFACE, in_signature="ss", out_signature="v")
    def Get(self, interface, name):
        return self.GetAll(interface).get(name, dbus.UInt32(0))

    @dbus.service.method(dbus.PROPERTIES_IFACE, in_signature="s", out_signature="a{sv}")
    def GetAll(self, interface):
        return {"version": dbus.UInt32(1), "IsCameraPresent": dbus.Boolean(True)} if interface == CAMERA else {}

    @dbus.service.method(CAMERA, in_signature="a{sv}", out_signature="o", sender_keyword="sender")
    def AccessCamera(self, options, sender=None):
        token = options["handle_token"]
        if not token.replace("_", "").isalnum() or len(token) > 160:
            raise ValueError("Invalid camera request")
        path = PATH + "/request/" + sender[1:].replace(".", "_") + "/" + token
        def ready():
            message = dbus.lowlevel.SignalMessage(path, "org.freedesktop.portal.Request", "Response")
            message.set_destination(sender)
            message.append(0, {}, signature="ua{sv}")
            self.connection.send_message(message)
            return False

        GLib.idle_add(ready)
        return path

    @dbus.service.method(CAMERA, in_signature="a{sv}", out_signature="h")
    def OpenPipeWireRemote(self, options):
        with socket.socket(socket.AF_UNIX) as channel:
            channel.connect(str(RUNTIME / "pipewire-0"))
            return dbus.types.UnixFd(channel.fileno())


def wait_for(test, label):
    end = time.monotonic() + 6
    while not test():
        if time.monotonic() >= end:
            raise RuntimeError(label)
        time.sleep(0.04)


def main():
    RUNTIME.mkdir(mode=0o700)
    address = "unix:path=" + str(RUNTIME / "bus")
    os.environ.update(XDG_RUNTIME_DIR=str(RUNTIME), DBUS_SESSION_BUS_ADDRESS=address,
                      PULSE_SERVER="unix:" + str(RUNTIME / "pulse/native"),
                      XDG_CONFIG_HOME=str(RUNTIME / "config"), XDG_CACHE_HOME=str(RUNTIME / "cache"),
                      XDG_STATE_HOME=str(RUNTIME / "state"))
    config = RUNTIME / "config/wireplumber/wireplumber.conf.d"
    config.mkdir(parents=True)
    (config / "hutr.conf").write_text("""
wireplumber.profiles = {
  hutr = {
    inherits = [ base ]
    metadata.sm-settings = required
    metadata.sm-objects = required
    policy.standard = required
  }
}
""")
    with ExitStack() as stack:
        def spawn(*args, **kwargs):
            child = stack.enter_context(subprocess.Popen(args, stdout=subprocess.DEVNULL, **kwargs))
            stack.callback(child.terminate)
            return child

        spawn("dbus-daemon", "--session", "--nofork", "--address=" + address)
        wait_for((RUNTIME / "bus").is_socket, "D-Bus did not start")
        DBusGMainLoop(set_as_default=True)
        bus = dbus.SessionBus()
        name = dbus.service.BusName(DESKTOP, bus=bus)
        camera = Camera(name, PATH)
        loop = GLib.MainLoop()
        threading.Thread(target=loop.run, daemon=True).start()
        stack.callback(loop.quit)
        spawn("pipewire")
        wait_for((RUNTIME / "pipewire-0").is_socket, "PipeWire did not start")
        spawn("wireplumber", "-p", "hutr")
        spawn("pipewire-pulse")
        wait_for((RUNTIME / "pulse/native").is_socket, "Pulse did not start")
        subprocess.run(["pactl", "load-module", "module-pipe-source", "source_name=hutr",
                        "source_properties=device.description=Hutr_Virtual_Microphone",
                        "file=" + str(RUNTIME / "mic"), "format=s16le", "rate=48000", "channels=1"],
                       check=True, stdout=subprocess.DEVNULL, timeout=5)
        video = spawn("gst-launch-1.0", "fdsrc", "fd=0", "!", "rawvideoparse", "format=rgba",
              "width=640", "height=360", "framerate=25/1", "!", "queue", "leaky=downstream",
              "max-size-buffers=1", "!", "videoconvert", "!", "video/x-raw,format=I420", "!",
              "pipewiresink", "mode=provide", "client-name=Hutr Virtual Camera",
              "stream-properties=props,media.class=Video/Source,media.role=Camera,node.name=Hutr_Virtual_Camera,node.description=Hutr_Virtual_Camera",
              stdin=subprocess.PIPE, bufsize=0)
        microphone = os.open(RUNTIME / "mic", os.O_RDWR | os.O_NONBLOCK)
        stack.callback(os.close, microphone)
        inputs = Inputs()
        threading.Thread(target=asyncio.run, args=(inputs.feed(video, microphone),), daemon=True).start()
        wait_for(lambda: b"Hutr_Virtual_Camera" in subprocess.check_output(["wpctl", "status"], timeout=2),
                 "Camera did not start")
        monitor = spawn("gst-launch-1.0", "pipewiresrc", "target-object=Hutr_Virtual_Camera", "!",
                        "video/x-raw,format=I420,width=640,height=360,framerate=25/1", "!", "fakesink", "sync=false")
        wait_for(lambda: monitor.poll() is None and b"Hutr_Virtual_Camera" in subprocess.check_output(["pw-link", "-l"], timeout=2),
                 "Camera monitor did not connect")
        browser = spawn(*sys.argv[1:], pass_fds=(3, 4))
        os.close(3)
        os.close(4)
        return browser.wait()


if __name__ == "__main__":
    sys.exit(main())
