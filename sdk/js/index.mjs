import { spawn } from "node:child_process";
import { createInterface } from "node:readline";

const TOKEN_RE = /^[0-9a-f]{64}$/;
const STARTUP_RE = /^Hutr Browser: (http:\/\/127\.0\.0\.1:[0-9]{1,5})\/#([0-9a-f]{64})$/;
const LOOPBACK_RE = /^http:\/\/127\.0\.0\.1:([1-9][0-9]{0,4})\/?$/;
const BROWSERS = new Set(["chrome", "edge", "safari", "firefox"]);
const OS_LIST = new Set(["windows", "macos", "linux", "android", "ios"]);

export class HutrError extends Error {
  constructor(message, status = null) {
    super(message);
    this.name = "HutrError";
    this.status = status;
  }
}

function validateOrigin(origin, allowRemote) {
  if (typeof origin !== "string" || !origin.trim()) {
    throw new TypeError("Origin must be a non-empty string");
  }
  const trimmed = origin.trim().replace(/\/+$/, "");
  if (allowRemote) {
    const parsed = new URL(trimmed);
    if (
      (parsed.protocol !== "http:" && parsed.protocol !== "https:") ||
      !parsed.hostname ||
      (parsed.pathname && parsed.pathname !== "/") ||
      parsed.search ||
      parsed.hash ||
      parsed.username ||
      parsed.password
    ) {
      throw new RangeError("Origin must be http(s)://host[:port]");
    }
    return parsed.origin;
  }
  const match = LOOPBACK_RE.exec(trimmed);
  if (!match || Number(match[1]) > 65535) {
    throw new RangeError("Origin must be http://127.0.0.1:<port>");
  }
  return trimmed;
}

export class Hutr {
  constructor(origin, token, { allowRemote = false } = {}) {
    if (typeof allowRemote !== "boolean") {
      throw new TypeError("allowRemote must be boolean");
    }
    if (typeof token !== "string" || !TOKEN_RE.test(token)) {
      throw new RangeError("Token must be 64 lowercase hex characters");
    }
    this.origin = validateOrigin(origin, allowRemote);
    this.allowRemote = allowRemote;
    this._token = token;
    this._proc = null;
  }

  static fromEnv({ allowRemote } = {}) {
    const remote =
      allowRemote === undefined
        ? process.env.HUTR_ALLOW_REMOTE === "1"
        : allowRemote;
    const origin = process.env.HUTR_ORIGIN;
    const token = process.env.HUTR_TOKEN;
    if (!origin || !token) {
      throw new Error("Set HUTR_ORIGIN and HUTR_TOKEN environment variables");
    }
    return new Hutr(origin, token, { allowRemote: remote });
  }

  static async launch(
    executable,
    { dataDir = undefined, headless = true, launcher = false, timeoutMs = 90000 } = {}
  ) {
    if (launcher && headless) {
      throw new RangeError("Cannot combine launcher=true with headless=true");
    }
    const env = {
      ...process.env,
      HUTR_PORT: "0",
      HUTR_HEADLESS: headless ? "1" : "0",
    };
    delete env.HUTR_TOKEN;
    delete env.HUTR_ORIGIN;
    if (dataDir !== undefined) {
      env.HUTR_DATA_DIR = String(dataDir);
    }
    const args = ["--serve-stdio"];
    if (launcher) {
      args.push("--with-launcher");
    }
    const proc = spawn(executable, args, {
      env,
      stdio: ["pipe", "pipe", "ignore"],
    });
    const rl = createInterface({ input: proc.stdout });
    let timer;
    try {
      const [origin, token] = await new Promise((resolve, reject) => {
        timer = setTimeout(() => {
          reject(new HutrError("Hutr did not report API endpoint in time"));
        }, timeoutMs);
        rl.once("line", (line) => {
          const match = STARTUP_RE.exec(line.trim());
          if (!match) {
            reject(new HutrError("Unexpected Hutr startup output"));
            return;
          }
          resolve([match[1], match[2]]);
        });
        proc.once("exit", (code) => {
          reject(new HutrError(`Hutr exited before startup with code ${code}`));
        });
        proc.once("error", reject);
      });
      const client = new Hutr(origin, token);
      client._proc = proc;
      return client;
    } catch (error) {
      proc.kill();
      throw error;
    } finally {
      clearTimeout(timer);
      rl.close();
    }
  }

  async close() {
    this._token = null;
    const proc = this._proc;
    this._proc = null;
    if (!proc) return;
    await new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        proc.kill();
        reject(new HutrError("Hutr process did not stop in time"));
      }, 90000);
      proc.once("exit", () => {
        clearTimeout(timer);
        resolve();
      });
      proc.stdin.end();
    });
  }

  async call(method, params = {}) {
    if (!this._token) {
      throw new HutrError("Hutr client is closed");
    }
    if (typeof method !== "string" || !method.trim()) {
      throw new TypeError("Method must be a non-empty string");
    }
    const response = await fetch(`${this.origin}/api/v1`, {
      method: "POST",
      headers: {
        Authorization: `Bearer ${this._token}`,
        "Content-Type": "application/json",
      },
      body: JSON.stringify({ method: method.trim(), ...params }),
    });
    if (response.status >= 300 && response.status < 400) {
      throw new HutrError("Hutr API returned unexpected redirect", response.status);
    }
    if (response.status === 401 || response.status === 403) {
      throw new HutrError("Unauthorized access to Hutr API", response.status);
    }
    const data = await response.json();
    if (!response.ok) {
      throw new HutrError(data?.error || "Hutr API error", response.status);
    }
    return data;
  }

  async listProfiles() {
    const res = await this.call("list_profiles");
    return res.profiles;
  }

  async profileCatalog(filter = {}) {
    const res = await this.call("profile_catalog", { filter });
    return res.profiles;
  }

  async createProfile(name, { runtime = "local", presetId = null, windowSize = null, startUrls = null } = {}) {
    if (typeof name !== "string" || !name.trim()) {
      throw new RangeError("Profile name is required");
    }
    const settings = { runtime };
    if (windowSize === "system") {
      settings.systemWindowSize = true;
    } else if (Array.isArray(windowSize)) {
      settings.windowSize = windowSize;
    }
    if (startUrls !== null) {
      settings.startUrls = startUrls;
    }
    const res = await this.call("save", {
      entity: "profile",
      value: { name: name.trim(), presetId, settings },
    });
    return res.id;
  }

  async quickCreateProfile({ name = null, browser = null, os = null, folder = null, disposable = false } = {}) {
    if (browser !== null && !BROWSERS.has(browser)) {
      throw new RangeError("Allowed browsers: chrome, edge, safari, firefox");
    }
    if (os !== null && !OS_LIST.has(os)) {
      throw new RangeError("Allowed OS values: windows, macos, linux, android, ios");
    }
    const res = await this.call("quick_create_profile", {
      spec: { name, browser, os, folder, disposable: Boolean(disposable) },
    });
    return res.id;
  }

  async duplicateProfile(id) {
    const res = await this.call("duplicate_profile", { id });
    return res.id;
  }

  async deleteProfile(id, { wipeDisk = false } = {}) {
    await this.call("delete_profile", { id, wipeDisk: Boolean(wipeDisk) });
  }

  async startProfile(id, { headless = undefined } = {}) {
    const params = headless === undefined ? { id } : { id, headless: Boolean(headless) };
    return this.call("start", params);
  }

  async stopProfile(id) {
    return this.call("stop", { id });
  }

  async startBatch(ids, { scenario = null, inputs = {} } = {}) {
    const res = await this.call("start_batch", { ids, scenario, inputs });
    return res.profiles;
  }

  async stopBatch(targets) {
    const res = await this.call("stop_batch", { targets });
    return res.profiles;
  }

  async listPresets() {
    const res = await this.call("list_presets");
    return res.presets;
  }

  async createPreset(name, changes = {}) {
    const res = await this.call("create_preset", { name, changes });
    return res.id;
  }

  async getCookies(id) {
    const res = await this.call("get_cookies", { id });
    return res.cookies;
  }

  async importCookiesText(id, text) {
    const res = await this.call("import_cookies_text", { id, text });
    return res.imported;
  }

  async exportCookies(id, { format = "json" } = {}) {
    if (format !== "json" && format !== "netscape") {
      throw new RangeError("Cookie format must be json or netscape");
    }
    const res = await this.call("export_cookies", { id, format });
    return res.data;
  }

  async clearCookies(id) {
    await this.call("clear_cookies", { id });
  }

  async cookieRobot(id, urls, { dwellSecs = 4, headless = false, closeAfter = false } = {}) {
    return this.call("cookie_robot", {
      id,
      spec: { urls, dwellSecs, headless: Boolean(headless), closeAfter: Boolean(closeAfter) },
    });
  }

  async listTabs(id) {
    const res = await this.call("list_tabs", { id });
    return res.tabs;
  }

  async openTab(id, url = null, { background = false } = {}) {
    return this.call("open_tab", { id, url, background: Boolean(background) });
  }

  async activateTab(id, tab) {
    return this.call("activate_tab", { id, tab });
  }

  async closeTab(id, tab) {
    return this.call("close_tab", { id, tab });
  }

  async execute(id, step, { tab = null } = {}) {
    return this.call("execute", { id, tab, step });
  }

  async moveCursor(
    id,
    {
      selector = null,
      x = null,
      y = null,
      fromX = null,
      fromY = null,
      durationMs = null,
      click = false,
      scrollY = 0,
      showCursor = null,
      tab = null,
    } = {}
  ) {
    return this.call("move_cursor", {
      id,
      spec: { selector, x, y, fromX, fromY, durationMs, click: Boolean(click), scrollY, showCursor, tab },
    });
  }

  async cdpCall(id, cdpMethod, params = {}, { tab = null } = {}) {
    if (typeof cdpMethod !== "string" || !cdpMethod.includes(".")) {
      throw new RangeError("cdpMethod must be in Domain.method format");
    }
    return this.call("cdp_call", { id, tab, cdpMethod: cdpMethod.trim(), params });
  }

  async saveScenario(name, steps, { id = null } = {}) {
    const res = await this.call("save", {
      entity: "scenario",
      id,
      value: { name, steps },
    });
    return res.id;
  }

  async runScenario(id, scenario, { tab = null, inputs = {} } = {}) {
    const res = await this.call("run", { id, scenario, tab, inputs });
    return res.id;
  }

  async getRun(id, { waitMs = 0 } = {}) {
    return this.call("get_run", { id, waitMs });
  }

  async checkProxy(id) {
    return this.call("check_proxy", { id });
  }

  async probeProxyIp(id) {
    return this.call("probe_proxy_ip", { id });
  }

  async journal(filter = {}) {
    return this.call("journal", { filter });
  }
}
