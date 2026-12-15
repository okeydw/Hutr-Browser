import argparse
import array
import json
import os
from pathlib import Path
import subprocess
import tempfile
import threading
import wave
from contextlib import ExitStack
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from urllib.error import HTTPError
from urllib.parse import urlencode
from urllib.request import Request, urlopen


def fixtures(root, ffmpeg):
    def generate(name, *args):
        subprocess.run([ffmpeg, "-nostdin", "-v", "error", *args, str(root / name)], check=True)

    video = ["-f", "lavfi", "-i", "color=red:s=64x48:r=24:d=1"]
    def tone(hz):
        return ["-f", "lavfi", "-i", f"sine=frequency={hz}:duration=1"]

    for name in ("tracks.mov", "tracks.mp4"):
        generate(name, *video, *tone(440), *tone(750), "-map", "0:v", "-map", "1:a", "-map", "2:a",
                 "-c:v", "mpeg4", "-c:a", "aac", "-disposition:a:0", "0", "-disposition:a:1", "default")
    generate("voice.mp3", *tone(600), "-c:a", "libmp3lame")
    generate("voice.m4a", *tone(900), "-c:a", "aac")
    generate("silent.mp4", *video, "-c:v", "mpeg4")
    (root / "broken.mov").write_bytes(b"not a movie")


def verify(root, address):
    origin, token = address.split("/#", 1)
    media = root / "data" / "media"
    sources = {}

    def send(name, kind, track=None):
        params = {"format": Path(name).suffix[1:], "kind": kind}
        if track is not None:
            params["track"] = track
        url = origin + "/api/v1/media?" + urlencode(params)
        req = Request(url, (root / name).read_bytes(), {"Authorization": f"Bearer {token}"})
        with urlopen(req, timeout=30) as reply:
            return json.load(reply)

    def check_audio(name, index, expected):
        result = send(name, "microphone", index)
        with wave.open(str(media / result["file"]), "rb") as wav:
            assert (wav.getframerate(), wav.getsampwidth(), wav.getnchannels()) == (48000, 2, 1)
            wav.setpos(8000)
            samples = array.array("h", wav.readframes(24000))
            hz = sum(a < 0 <= b for a, b in zip(samples, samples[1:])) * 48000 / len(samples)
            assert abs(hz - expected) < 6, (hz, expected)
        sources[name, expected] = result["file"]

    for name in ("tracks.mov", "tracks.mp4"):
        video, = send(name, "camera")["tracks"]
        result = send(name, "camera", video["index"])
        sources[name, "camera"] = result["file"]
        with (media / result["file"]).open("rb") as frame:
            assert b"W64 H48" in frame.readline()
            assert frame.readline().startswith(b"FRAME")
            yuv = frame.read(64 * 48 * 3 // 2)
            assert abs(yuv[0] - 81) < 5 and abs(yuv[-1] - 240) < 5
        first, second = send(name, "microphone")["tracks"]
        assert second["disposition"]["default"] == 1
        check_audio(name, first["index"], 440)
        check_audio(name, second["index"], 750)
    for name, hz in (("voice.mp3", 600), ("voice.m4a", 900)):
        audio, = send(name, "microphone")["tracks"]
        check_audio(name, audio["index"], hz)
    before = set(media.iterdir())
    for name, kind, track in (("silent.mp4", "microphone", None), ("broken.mov", "camera", None),
                              ("tracks.mp4", "microphone", 0)):
        try:
            send(name, kind, track)
            raise AssertionError(f"Unexpected success for {name}")
        except HTTPError as error:
            assert error.code == 400
    assert set(media.iterdir()) == before
    return sources


CAPTURE_PAGE = """<!doctype html><meta charset=utf-8><title>Media capture</title>
<button id="sample">Sample</button>
<script>
async function sample() {
    const audio = new AudioContext();
    let stream;
    try {
        await audio.resume();
        stream = await navigator.mediaDevices.getUserMedia({video:true,
            audio:{echoCancellation:false,noiseSuppression:false,autoGainControl:false}});
        const source = audio.createMediaStreamSource(stream);
        const analyser = audio.createAnalyser();
        source.connect(analyser);
        const video = document.createElement('video');
        video.muted = true;
        video.srcObject = stream;
        await video.play();
        await new Promise(resolve => video.requestVideoFrameCallback(resolve));
        const canvas = document.createElement('canvas').getContext('2d');
        canvas.drawImage(video, 0, 0);
        await new Promise(resolve => setTimeout(resolve, 400));
        const bins = new Uint8Array(analyser.frequencyBinCount);
        analyser.getByteFrequencyData(bins);
        const hz = bins.indexOf(Math.max(...bins)) * audio.sampleRate / analyser.fftSize;
        return {rgb:[...canvas.getImageData(0,0,1,1).data], hz};
    } finally {
        if (stream) stream.getTracks().forEach(track => track.stop());
        await audio.close();
    }
}
document.querySelector('button').onclick = () => { window.capture = sample(); };
</script>"""


def verify_capture(root, address, sources, runtime):
    from selenium import webdriver
    from selenium.common.exceptions import WebDriverException
    from selenium.webdriver.common.by import By
    from selenium.webdriver.remote.client_config import AuthType, ClientConfig
    from selenium.webdriver.support.ui import WebDriverWait
    from guest_fixture import PORT, start_guest_fixture

    origin, token = address.split("/#", 1)
    auth = {"Content-Type": "application/json", "Authorization": f"Bearer {token}"}

    def rpc(method, **params):
        body = json.dumps({"method": method, **params}).encode()
        with urlopen(Request(origin + "/api/v1", body, auth), timeout=30) as reply:
            return json.load(reply)

    with ExitStack() as stack:
        port = PORT
        if runtime == "local":
            pages = root / "fixture"
            pages.mkdir()
            (pages / "index.html").write_text(CAPTURE_PAGE, encoding="utf-8")
            server = stack.enter_context(ThreadingHTTPServer(("127.0.0.1", 0), partial(SimpleHTTPRequestHandler, directory=pages)))
            threading.Thread(target=server.serve_forever, daemon=True).start()
            stack.callback(server.shutdown)
            port = server.server_port
        page = f"http://127.0.0.1:{port}/"
        profile = None
        previous = None
        for movie, sound, expected in (("tracks.mov", "tracks.mov", 440), ("tracks.mov", "tracks.mov", 440),
                                       ("tracks.mp4", "tracks.mp4", 750), ("tracks.mov", "voice.mp3", 600),
                                       ("tracks.mp4", "voice.m4a", 900)):
            media = {"cameraFile":sources[movie, "camera"], "microphoneFile":sources[sound, expected]}
            if media != previous:
                value = {"name":"Media capture", "settings":{"runtime":runtime, "emulation":media}}
                profile = rpc("save", entity="profile", id=profile, value=value)["id"]
                previous = media
            options = webdriver.ChromeOptions()
            options.set_capability("hutr:profileId", profile)
            config = ClientConfig(remote_server_addr=origin + "/webdriver", auth_type=AuthType.BEARER, token=token)
            with webdriver.Remote(command_executor=origin + "/webdriver", options=options, client_config=config) as driver:
                driver.command_executor.add_command("setPermission", "POST", "/session/$sessionId/permissions")
                if runtime == "isolated":
                    start_guest_fixture(profile, {"/":CAPTURE_PAGE})
                def open_page(browser):
                    try:
                        browser.get(page)
                    except WebDriverException as error:
                        if "ERR_CONNECTION_REFUSED" in str(error):
                            return False
                        raise
                    return browser.title == "Media capture"
                WebDriverWait(driver, 10).until(open_page)
                def permission(name, state):
                    driver.execute("setPermission", {"descriptor":{"name":name}, "state":state})
                states = "return Promise.all(['camera','microphone'].map(async name => (await navigator.permissions.query({name})).state))"
                assert "granted" not in driver.execute_script(states)
                permission("camera", "denied")
                assert driver.execute_script("return navigator.mediaDevices.getUserMedia({video:true}).then(s => {s.getTracks().forEach(t=>t.stop()); return 'allowed'}, e=>e.name)") == "NotAllowedError"
                permission("camera", "granted")
                permission("microphone", "granted")
                assert driver.execute_script(states) == ["granted", "granted"]
                driver.find_element(By.ID, "sample").click()
                measured = driver.execute_script("return window.capture")
                r, g, b, _ = measured["rgb"]
                assert r > 200 and g < 40 and b < 40 and abs(measured["hz"] - expected) < 35, measured
                driver.get(page.replace("127.0.0.1", "localhost"))
                assert driver.title == "Media capture" and "granted" not in driver.execute_script(states)
            print(f"{runtime}: {movie} + {sound}, measured {measured['hz']:.0f} Hz", flush=True)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("hutr")
    parser.add_argument("chromium")
    parser.add_argument("--capture", choices=("local", "isolated", "both"))
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        fixtures(root, os.environ.get("HUTR_FFMPEG", "ffmpeg"))
        env = dict(os.environ, HUTR_CHROMIUM=args.chromium, HUTR_DATA_DIR=str(root / "data"),
                   HUTR_HEADLESS="1", HUTR_PORT="0")
        with subprocess.Popen([args.hutr, "--serve-only"], env=env, stdout=subprocess.PIPE, text=True) as server:
            try:
                address = server.stdout.readline().strip().removeprefix("Hutr Browser: ")
                sources = verify(root, address)
                if args.capture:
                    for runtime in (("local", "isolated") if args.capture == "both" else (args.capture,)):
                        verify_capture(root, address, sources, runtime)
            finally:
                server.terminate()
    print("MOV, MP4, MP3, M4A, track selection and import failure checks passed")


if __name__ == "__main__":
    main()
