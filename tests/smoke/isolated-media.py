import base64
import json
import os
import runpy
import select
import subprocess
import sys
import time
import uuid
from pathlib import Path


smoke = runpy.run_path(str(Path(__file__).with_name("smoke-isolated-session.py")))
Cdp = smoke["Cdp"]
origin = "https://hutr-media.test"


def run(peer):
    target = peer.call("Target.createTarget", {"url":"about:blank"})["targetId"]
    session = peer.call("Target.attachToTarget", {"targetId":target,"flatten":True})["sessionId"]

    def call(method, **params):
        return peer.call(method, params, session)

    def evaluate(js):
        result = call("Runtime.evaluate", expression=js, userGesture=True, returnByValue=True, awaitPromise=True)
        return result["result"].get("value", result["result"].get("description"))

    call("Fetch.enable", patterns=[{"urlPattern":origin + "/*"}])
    peer.process.stdin.write(json.dumps({"id":-1, "sessionId":session,"method":"Page.navigate",
                                        "params":{"url":origin + "/"}}).encode() + b"\0")
    peer.process.stdin.flush()
    while True:
        while 0 not in peer.buffer:
            assert select.select([peer.process.stdout], [], [], 10)[0]
            block = os.read(peer.process.stdout.fileno(), 65536)
            assert block
            peer.buffer.extend(block)
        end = peer.buffer.index(0)
        event = json.loads(peer.buffer[:end])
        del peer.buffer[:end+1]
        if event.get("method") == "Fetch.requestPaused":
            call("Fetch.fulfillRequest", requestId=event["params"]["requestId"], responseCode=200,
                 body=base64.b64encode(b"<title>Media</title>").decode(),
                 responseHeaders=[{"name":"Content-Type","value":"text/html"}])
            break
    time.sleep(0.35)
    call("Fetch.disable")
    assert evaluate("location.href") == origin + "/"
    peer.call("Browser.grantPermissions", {"origin":origin, "permissions":["audioCapture","videoCapture"]})
    report = evaluate("""(async () => {
        const devices = await navigator.mediaDevices.enumerateDevices();
        const id = name => devices.find(d => d.label === 'Hutr_Virtual_' + name).deviceId;
        const stream = await navigator.mediaDevices.getUserMedia({
            video:{deviceId:{exact:id('Camera')}},audio:{deviceId:{exact:id('Microphone')}}
        });
        const result = stream.getTracks().map(t => [t.label,t.readyState]);
        stream.getTracks().forEach(t => t.stop());
        return result;
    })()""")
    assert sorted(report) == [["Hutr_Virtual_Camera","live"],["Hutr_Virtual_Microphone","live"]], report
    print(report, flush=True)
    time.sleep(0.5)
    assert evaluate("navigator.mediaDevices.enumerateDevices().then(ds=>ds.some(d=>d.label==='Hutr_Virtual_Camera'))") is True


if __name__ == "__main__":
    profile = str(uuid.uuid4())
    print(profile, flush=True)
    visible = "--chromium-window" in sys.argv[2:]
    options = ["--chromium-window"] if visible else []
    with subprocess.Popen([sys.executable, sys.argv[1], "--virtual-media", "--profile", profile, *options],
                          stdin=subprocess.PIPE, stdout=subprocess.PIPE) as proc:
        try:
            peer = Cdp(proc)
            print(peer.call("Browser.getVersion")["product"], flush=True)
            run(peer)
            smoke["verify_sandbox"](peer, visible)
            peer.call("Browser.close")
            proc.wait(timeout=12)
        finally:
            if proc.poll() is None:
                proc.terminate()
