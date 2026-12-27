export class HutrError extends Error {
  status: number | null;
  constructor(message: string, status?: number | null);
}

export interface HutrOptions {
  allowRemote?: boolean;
}

export interface LaunchOptions {
  dataDir?: string;
  headless?: boolean;
  launcher?: boolean;
  timeoutMs?: number;
}

export interface QuickProfileSpec {
  name?: string | null;
  browser?: "chrome" | "edge" | "safari" | "firefox" | null;
  os?: "windows" | "macos" | "linux" | "android" | "ios" | null;
  folder?: string | null;
  disposable?: boolean;
}

export interface CursorMoveSpec {
  selector?: string | null;
  x?: number | null;
  y?: number | null;
  fromX?: number | null;
  fromY?: number | null;
  durationMs?: number | null;
  click?: boolean;
  scrollY?: number;
  showCursor?: boolean | null;
  tab?: string | null;
}

export class Hutr {
  origin: string;
  allowRemote: boolean;
  constructor(origin: string, token: string, options?: HutrOptions);
  static fromEnv(options?: HutrOptions): Hutr;
  static launch(executable: string, options?: LaunchOptions): Promise<Hutr>;
  close(): Promise<void>;
  call(method: string, params?: Record<string, unknown>): Promise<any>;
  listProfiles(): Promise<any[]>;
  profileCatalog(filter?: Record<string, unknown>): Promise<any[]>;
  createProfile(
    name: string,
    options?: {
      runtime?: "local" | "isolated";
      presetId?: string | null;
      windowSize?: [number, number] | "system" | null;
      startUrls?: string[] | null;
    }
  ): Promise<string>;
  quickCreateProfile(spec?: QuickProfileSpec): Promise<string>;
  duplicateProfile(id: string): Promise<string>;
  deleteProfile(id: string, options?: { wipeDisk?: boolean }): Promise<void>;
  startProfile(id: string, options?: { headless?: boolean }): Promise<any>;
  stopProfile(id: string): Promise<any>;
  startBatch(ids: string[], options?: { scenario?: string | null; inputs?: Record<string, string> }): Promise<any[]>;
  stopBatch(targets: Array<{ id: string; instanceId: string }>): Promise<any[]>;
  listPresets(): Promise<any[]>;
  createPreset(name: string, changes?: Record<string, unknown>): Promise<string>;
  getCookies(id: string): Promise<any[]>;
  importCookiesText(id: string, text: string): Promise<number>;
  exportCookies(id: string, options?: { format?: "json" | "netscape" }): Promise<string>;
  clearCookies(id: string): Promise<void>;
  cookieRobot(id: string, urls: string[], options?: { dwellSecs?: number; headless?: boolean; closeAfter?: boolean }): Promise<any>;
  listTabs(id: string): Promise<any[]>;
  openTab(id: string, url?: string | null, options?: { background?: boolean }): Promise<any>;
  activateTab(id: string, tab: string): Promise<any>;
  closeTab(id: string, tab: string): Promise<any>;
  execute(id: string, step: Record<string, unknown>, options?: { tab?: string | null }): Promise<any>;
  moveCursor(id: string, spec?: CursorMoveSpec): Promise<any>;
  cdpCall(id: string, cdpMethod: string, params?: Record<string, unknown>, options?: { tab?: string | null }): Promise<any>;
  saveScenario(name: string, steps: Record<string, unknown>[], options?: { id?: string | null }): Promise<string>;
  runScenario(id: string, scenario: string, options?: { tab?: string | null; inputs?: Record<string, string> }): Promise<string>;
  getRun(id: string, options?: { waitMs?: number }): Promise<any>;
  checkProxy(id: string): Promise<any>;
  probeProxyIp(id: string): Promise<any>;
  journal(filter?: Record<string, unknown>): Promise<any>;
}
