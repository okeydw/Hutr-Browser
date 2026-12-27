import assert from "node:assert/strict";
import http from "node:http";
import { Hutr, HutrError } from "./index.mjs";

const token = "a".repeat(64);
const seen = [];

const server = http.createServer((req, res) => {
  assert.equal(req.headers.authorization, `Bearer ${token}`);
  let body = "";
  req.on("data", (chunk) => {
    body += chunk;
  });
  req.on("end", () => {
    const payload = JSON.parse(body);
    seen.push(payload);
    res.setHeader("Content-Type", "application/json");
    if (payload.method === "list_profiles") {
      res.end(JSON.stringify({ profiles: [{ id: "p1", name: "Demo" }] }));
    } else if (payload.method === "quick_create_profile") {
      res.end(JSON.stringify({ id: "p2" }));
    } else if (payload.method === "cdp_call") {
      res.end(JSON.stringify({ result: { value: "OK" } }));
    } else if (payload.method === "fail_test") {
      res.statusCode = 400;
      res.end(JSON.stringify({ error: "boom" }));
    } else {
      res.end(JSON.stringify({ ok: true }));
    }
  });
});

await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
try {
  const { port } = server.address();
  const origin = `http://127.0.0.1:${port}`;
  assert.throws(() => new Hutr("http://10.0.0.1:47777", token), RangeError);
  const remote = new Hutr("https://hutr.example:8443", token, { allowRemote: true });
  assert.equal(remote.origin, "https://hutr.example:8443");
  const client = new Hutr(origin, token);
  const profiles = await client.listProfiles();
  assert.equal(profiles[0].name, "Demo");
  const id = await client.quickCreateProfile({ os: "ios", browser: "safari" });
  assert.equal(id, "p2");
  const cdp = await client.cdpCall("p2", "Runtime.evaluate", { expression: "1+1" });
  assert.equal(cdp.result.value, "OK");
  await assert.rejects(() => client.call("fail_test"), HutrError);
  assert.equal(seen[1].spec.os, "ios");
  assert.equal(seen[2].cdpMethod, "Runtime.evaluate");
  console.log("js sdk test ok");
} finally {
  server.close();
}
