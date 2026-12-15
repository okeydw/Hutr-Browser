import argparse
import getpass
import http.client
import json
import os
from pathlib import Path
import subprocess
import tempfile
from urllib.parse import urlsplit


def rpc(process, method, params, number=None):
    payload = {"jsonrpc": "2.0", "method": method, "params": params}
    if number is not None:
        payload["id"] = number
    process.stdin.write(json.dumps(payload) + "\n")
    process.stdin.flush()
    if number is not None:
        response = json.loads(process.stdout.readline())
        if response.get("id") != number or "result" not in response:
            raise RuntimeError("Unexpected local MCP response")
        return response["result"]


def complete(url, key, body):
    if url.scheme != "https" or not url.hostname or url.username or url.password or url.query or url.fragment:
        raise ValueError("Expected HTTPS API base")
    client = http.client.HTTPSConnection(url.hostname, url.port, timeout=40)
    try:
        client.request("POST", url.path.rstrip("/") + "/chat/completions",
                       json.dumps(body).encode(), {"Content-Type": "application/json",
                                                   "Authorization": "Bearer " + key})
        response = client.getresponse()
        print("HTTP", response.status, flush=True)
        raw = response.read(1024 * 1024)
        if response.status != 200:
            hint = raw.lower()
            for word in (b"tool_choice", b"api key", b"model", b"quota", b"rate limit", b"max_tokens", b"tool", b"balance"):
                if word in hint:
                    print("Provider mentions", word.decode())
                    break
            raise RuntimeError("Provider rejected request")
        result = json.loads(raw)
        print("Completion tokens", result.get("usage", {}).get("completion_tokens"), flush=True)
        choice = result["choices"][0]
        if choice.get("finish_reason") in ("length", "content_filter"):
            raise RuntimeError("Incomplete response")
        return choice["message"]
    finally:
        client.close()


def verify(binary, args, key):
    with tempfile.TemporaryDirectory() as work:
        env = dict(os.environ, HUTR_DATA_DIR=work)
        with subprocess.Popen([binary, "--mcp"], env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                              text=True, encoding="utf-8") as p:
            try:
                init = rpc(p, "initialize", {"protocolVersion": "2025-06-18", "capabilities": {},
                           "clientInfo": {"name": "hutr-smoke", "version": "1"}}, 1)
                rpc(p, "notifications/initialized", {})
                tool, = [v for v in rpc(p, "tools/list", {}, 2)["tools"] if v["name"] == "runtime_status"]
                print("Local MCP", init["protocolVersion"], tool["name"], flush=True)
                name = tool["name"]
                messages = [{"role": "user", "content": "Call runtime_status exactly once, then return only the targetChromium version string. No other tools."}]
                if args.online:
                    schema = {"type": "function", "function": {"name": name, "description": tool["description"],
                                                              "parameters": tool["inputSchema"]}}
                    body = {"model": args.model, "messages": messages, "tools": [schema], "max_tokens": 512}
                    if args.force:
                        body["tool_choice"] = {"type": "function", "function": {"name": name}}
                    answer = complete(args.url, key, body)
                    calls = answer.get("tool_calls", [])
                    if len(calls) != 1 or calls[0]["function"]["name"] != name or json.loads(calls[0]["function"]["arguments"]) != {}:
                        raise RuntimeError("No matching function call from model")
                    call = calls[0]
                    print("Model requested runtime_status", flush=True)
                result = rpc(p, "tools/call", {"name": name, "arguments": {}}, 3)
                data = json.loads(result["content"][0]["text"])
                version = data["targetChromium"]
                print("MCP targetChromium", version, flush=True)
                if args.online:
                    messages.extend([{"role": "assistant", "content": None, "tool_calls": calls},
                                     {"role": "tool", "tool_call_id": call["id"],
                                      "content": json.dumps({k:data[k] for k in ("version","platform","targetChromium")})}])
                    body.pop("tool_choice", None)
                    response = complete(args.url, key, body)
                    if version not in (response.get("content") or "") or response.get("tool_calls"):
                        raise RuntimeError("Final model response did not confirm the MCP result")
                    print("Model confirmed the local MCP version")
            finally:
                p.stdin.close()
                if p.wait(timeout=10) != 0:
                    raise RuntimeError("Unexpected MCP exit")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("binary", type=Path)
    parser.add_argument("--online", action="store_true")
    parser.add_argument("--force", action="store_true")
    parser.add_argument("--url", type=urlsplit)
    parser.add_argument("--model")
    options = parser.parse_args()
    if options.online and not (options.url and options.model):
        parser.error("Provide --url and --model for online check")
    secret = getpass.getpass("API key: ") if options.online else None
    try:
        verify(options.binary.resolve(strict=True), options, secret)
    except (OSError, ValueError, KeyError, TypeError, IndexError, http.client.HTTPException) as error:
        raise SystemExit(type(error).__name__) from None
