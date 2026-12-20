// The panel talks to the native Rust core through Tauri commands. Opened in a
// plain browser (npm run dev), it uses a simulated backend instead, so the UI
// can be designed and screenshotted without a Mac or a game.
import { invoke } from "@tauri-apps/api/core";

export type RunState = "paused" | "running" | "stopping";

export interface Profile {
  key: string;
  title: string;
  subtitle: string;
  /** The app whose window the profile watches. */
  windowApp: string | null;
}

export interface PanelView {
  /** "Unibot" for a release, "Unibot Dev" for a local build. */
  appName: string;
  profiles: Profile[];
  profile: string;
  preview: boolean;
  showClickIndicators: boolean;
  state: RunState;
  detail: string;
  runSeconds: number;
  canRun: boolean;
  canPause: boolean;
  canSwitch: boolean;
  permissions: { screenRecording: boolean; accessibility: boolean; accessibilityNeeded: boolean };
  activity: Activity;
}

export interface ActivityEvent {
  /** Wall clock, ms since the Unix epoch. */
  atMs: number;
  kind: "click" | "preview" | "error" | "info";
  text: string;
}

/** What the bot has done for the selected profile (running time only). */
export interface Activity {
  rules: { rule: string; count: number }[];
  total: number;
  perMinute: number;
  sinceLast: number | null;
  stuck: boolean;
  /** Newest first, at most 50. */
  log: ActivityEvent[];
}

export type Permission = "accessibility" | "screen-recording";

/** A game-window capture kept on disk; width/height are window points. */
export interface SnapshotInfo {
  id: string;
  name: string;
  width: number;
  height: number;
  url: string;
}

/** Panel choices kept between launches. */
export interface PanelSettings {
  lastProfile: string | null;
  lastTab: string | null;
  showClickIndicators?: boolean | null;
  /** The snapshot last shown in the Rules tab, by profile key. */
  snapshots: Record<string, string>;
}

/** The system-wide Run / Pause shortcut, such as "Alt+Shift+Space". */
export interface Hotkey {
  /** "" when off. */
  shortcut: string;
  default: string;
  /** Why the saved shortcut could not be turned on. */
  error: string | null;
}

/** A rule file and the revision it was read at. */
export interface RulesText {
  json: string;
  revision: string;
}

export interface SavedRules {
  /** The file's revision after the save. */
  revision: string;
  /** Rules the bot will skip as unfinished, and why. */
  skipped: string[];
}

/** True when a save was refused because the file changed underneath it. */
export const isStale = (error: unknown) => String(error).includes("stale:");

/** How to start `unibot mcp` from an AI client. */
export interface AiSetup {
  command: string;
  clients: AiClient[];
}

/** One MCP client and how to point it at Unibot. Unibot never edits it. */
export interface AiClient {
  id: string;
  name: string;
  /** "terminal": run `text`; "file": paste `text` into `path`. */
  kind: "terminal" | "file";
  text: string;
  path: string | null;
  hint: string;
  /** Its settings already start this Unibot. */
  added: boolean;
  /** It seems to be installed. */
  found: boolean;
}

export interface Backend {
  view(): Promise<PanelView>;
  settings(): Promise<PanelSettings>;
  setClickIndicators(enabled: boolean): Promise<void>;
  saveTab(tab: "control" | "rules"): Promise<void>;
  /** Remember the snapshot shown in a profile's Rules tab (null forgets it). */
  saveSnapshotChoice(key: string, id: string | null): Promise<void>;
  run(): Promise<void>;
  pause(): Promise<void>;
  selectProfile(key: string): Promise<boolean>;
  /** Adds Unibot to the permission's list and opens that System Settings page. */
  openPermission(kind: Permission): Promise<void>;
  /** Restarts Unibot (a new Screen Recording grant needs it). */
  relaunch(): Promise<void>;
  /** Apps with a visible window, for picking a new profile's game window. */
  listWindows(): Promise<string[]>;
  /** Makes a colour-rule profile (and selects it when paused); resolves to its key. */
  createProfile(title: string, windowApp: string): Promise<string>;
  updateProfile(key: string, title: string, windowApp: string): Promise<void>;
  /** Deletes a profile with its rules and snapshots. */
  deleteProfile(key: string): Promise<void>;
  /** Convert imported JSON into the current rule format before editing. */
  normalizeRules(json: string): Promise<string>;
  /** The profile's rule file as JSON (the saved copy, else an empty one) and its revision. */
  loadRules(key: string): Promise<RulesText>;
  /**
   * Saves the rule file unless it changed since `expectedRevision` (null saves
   * anyway). A refused save rejects with an error that starts with "stale:".
   */
  saveRules(key: string, json: string, expectedRevision: string | null): Promise<SavedRules>;
  /** The rule file's current revision, to notice changes made outside the panel. */
  rulesRevision(key: string): Promise<string>;
  listSnapshots(key: string): Promise<SnapshotInfo[]>;
  captureSnapshot(key: string): Promise<SnapshotInfo>;
  deleteSnapshot(key: string, id: string): Promise<void>;
  /** How to connect Claude Code or Claude Desktop. */
  aiSetup(): Promise<AiSetup>;
  /** The Run / Pause hotkey. */
  hotkey(): Promise<Hotkey>;
  /** Saves and turns on a new Run / Pause shortcut ("" turns it off). Rejects if another app has it. */
  setHotkey(shortcut: string): Promise<Hotkey>;
  /** Turns the shortcut off while the panel records a new one (false turns it back on). */
  holdHotkey(hold: boolean): Promise<void>;
}

const inTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

const tauriBackend: Backend = {
  view: () => invoke<PanelView>("panel_view"),
  settings: () => invoke<PanelSettings>("panel_settings"),
  setClickIndicators: (enabled) => invoke("set_click_indicators", { enabled }),
  saveTab: (tab) => invoke("save_tab", { tab }),
  saveSnapshotChoice: (key, id) => invoke("save_snapshot_choice", { key, id }),
  run: () => invoke("run_bot"),
  pause: () => invoke("pause_bot"),
  selectProfile: (key) => invoke<boolean>("select_profile", { key }),
  openPermission: (kind) => invoke("open_permission", { kind }),
  relaunch: () => invoke("relaunch"),
  listWindows: () => invoke<string[]>("list_windows"),
  createProfile: (title, windowApp) => invoke<string>("create_profile", { title, windowApp }),
  updateProfile: (key, title, windowApp) => invoke("update_profile", { key, title, windowApp }),
  deleteProfile: (key) => invoke("delete_profile", { key }),
  normalizeRules: (json) => invoke<string>("rules_normalize", { json }),
  loadRules: (key) => invoke<RulesText>("rules_load", { key }),
  saveRules: (key, json, expectedRevision) => invoke<SavedRules>("rules_save", { key, json, expectedRevision }),
  rulesRevision: (key) => invoke<string>("rules_revision", { key }),
  listSnapshots: (key) => invoke<SnapshotInfo[]>("snapshot_list", { key }),
  captureSnapshot: (key) => invoke<SnapshotInfo>("snapshot_capture", { key }),
  deleteSnapshot: (key, id) => invoke("snapshot_delete", { key, id }),
  aiSetup: () => invoke<AiSetup>("ai_setup"),
  hotkey: () => invoke<Hotkey>("hotkey_view"),
  setHotkey: (shortcut) => invoke<Hotkey>("hotkey_set", { shortcut }),
  holdHotkey: (hold) => invoke("hotkey_hold", { hold }),
};

/** The browser preview's stand-in for the store's revision hash. */
function revisionOf(text: string | null): string {
  if (text === null) return "none";
  let hash = 0x811c9dc5;
  for (let i = 0; i < text.length; i++) hash = Math.imul(hash ^ text.charCodeAt(i), 0x01000193) >>> 0;
  return hash.toString(16).padStart(8, "0");
}

const DEFAULT_HOTKEY = "F16";

/** A browser-only stand-in that mimics the Rust panel's rules. */
export function mockBackend(): Backend {
  const params = new URLSearchParams(location.search);
  const preview = params.has("preview");
  const custom = (key: string, title: string, windowApp: string): Profile => ({
    key,
    title,
    subtitle: `Colour rules · ${windowApp}`,
    windowApp,
  });
  // ?empty starts with no profiles, like after deleting them all.
  const profiles: Profile[] = params.has("empty")
    ? []
    : [custom("my-game", "My game", "iPhone Mirroring"), custom("sample-idle-game", "Sample idle game", "iPhone Mirroring")];
  const ready = (key: string) => {
    const p = profiles.find((x) => x.key === key);
    if (!p) return "Make a profile with New profile to start.";
    return `Ready. Open ${p.title} in ${p.windowApp}.`;
  };
  const slug = (title: string) => {
    const base = title.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "").slice(0, 40) || "profile";
    let key = base;
    for (let n = 2; profiles.some((p) => p.key === key); n++) key = `${base}-${n}`;
    return key;
  };
  const activity = [
    "Challenge tower · Two-frame check passed",
    "Get tower rewards · Waiting for cooldown",
    "Go to Tower · Waiting for checks",
    "No rule matches · Waiting",
  ];
  let profile = params.get("profile") ?? profiles[0]?.key ?? "";
  let running = params.has("running");
  let detail = running ? activity[0] : ready(profile);
  let accumulated = running ? 754 : 0;
  let resumedAt = Date.now();
  const captures: Record<string, SnapshotInfo[]> = {};
  // Simulated activity: a click every 2.5 s while running, ?stuck forces the warning.
  const log: ActivityEvent[] = [];
  const counts: Record<string, number> = {};
  let lastClick: number | null = null;
  let nextClick = 0;
  const rulesFor = () => ["Challenge tower", "Get tower rewards", "Go to Tower"];
  const push = (kind: ActivityEvent["kind"], text: string) => {
    log.unshift({ atMs: Date.now(), kind, text });
    log.length = Math.min(log.length, 50);
  };
  // Panel choices persist in localStorage, like settings.json in the app.
  const SETTINGS = "unibot.settings.v1";
  const loadSettings = (): PanelSettings => ({
    lastProfile: null,
    lastTab: null,
    snapshots: {},
    ...(JSON.parse(localStorage.getItem(SETTINGS) ?? "{}") as Partial<PanelSettings>),
  });
  const editSettings = (edit: (s: PanelSettings) => void) => {
    const s = loadSettings();
    edit(s);
    localStorage.setItem(SETTINGS, JSON.stringify(s));
  };
  let hotkey = DEFAULT_HOTKEY;
  const t0 = Date.now();
  const elapsed = () => accumulated + (running ? (Date.now() - resumedAt) / 1000 : 0);
  return {
    async settings() {
      return loadSettings();
    },
    async setClickIndicators(enabled) {
      editSettings((s) => (s.showClickIndicators = enabled));
    },
    async saveTab(tab) {
      editSettings((s) => (s.lastTab = tab));
    },
    async saveSnapshotChoice(key, id) {
      editSettings((s) => {
        if (id) s.snapshots[key] = id;
        else delete s.snapshots[key];
      });
    },
    async view() {
      const t = (Date.now() - t0) / 1000;
      if (running) detail = activity[Math.floor(t / 2.5) % activity.length];
      if (running && !params.has("stuck") && elapsed() >= nextClick) {
        const names = rulesFor();
        const rule = names[Math.floor(elapsed() / 2.5) % 3 === 2 ? 1 : Math.floor(elapsed()) % 2 ? 0 : 2];
        counts[rule] = (counts[rule] ?? 0) + 1;
        lastClick = elapsed();
        nextClick = elapsed() + 2.5;
        push(preview ? "preview" : "click", `${rule} → ${preview ? "would click" : "click"} (${120 + names.indexOf(rule) * 40}, 563)`);
      }
      const since = lastClick ?? (log.length ? 0 : null);
      const sinceLast = params.has("stuck") && running ? 195 : since === null ? null : Math.floor(elapsed() - since);
      return {
        appName: params.has("dev") ? "Unibot Dev" : "Unibot",
        profiles: [...profiles],
        profile,
        preview,
        showClickIndicators: loadSettings().showClickIndicators ?? true,
        state: running ? "running" : "paused",
        detail,
        runSeconds: Math.floor(elapsed()),
        canRun: !running && profiles.some((p) => p.key === profile),
        canPause: running,
        canSwitch: !running,
        activity: {
          rules: Object.entries(counts)
            .map(([rule, count]) => ({ rule, count }))
            .sort((a, b) => b.count - a.count),
          total: Object.values(counts).reduce((a, b) => a + b, 0),
          perMinute: Math.min(24, Object.values(counts).reduce((a, b) => a + b, 0)),
          sinceLast,
          stuck: running && (sinceLast ?? 0) >= 180,
          log: [...log],
        },
        permissions: {
          screenRecording: !params.has("norec"),
          accessibility: !params.has("noax"),
          accessibilityNeeded: !preview,
        },
      };
    },
    async run() {
      if (running || !profiles.some((p) => p.key === profile)) return;
      running = true;
      resumedAt = Date.now();
      push("info", "Running");
      detail = "Reading a fresh game screenshot…";
    },
    async pause() {
      if (!running) return;
      accumulated = elapsed();
      running = false;
      detail = "Paused: Pause pressed. No new clicks will be sent.";
      push("info", "Paused: Pause pressed");
    },
    async selectProfile(key) {
      if (running) return false;
      if (key !== profile) {
        profile = key;
        detail = ready(key);
      }
      return true;
    },
    async openPermission() {},
    async listWindows() {
      await new Promise((r) => setTimeout(r, 400)); // like a real window scan
      return ["Finder", "iPhone Mirroring", "Safari", "Steam"];
    },
    async createProfile(title, windowApp) {
      if (!title.trim()) throw new Error("Give the profile a name.");
      const p = custom(slug(title), title.trim(), windowApp);
      profiles.push(p);
      if (!running) {
        profile = p.key;
        detail = ready(p.key);
      }
      return p.key;
    },
    async updateProfile(key, title, windowApp) {
      const i = profiles.findIndex((p) => p.key === key);
      if (i < 0) throw new Error("Unknown profile");
      profiles[i] = custom(key, title.trim(), windowApp);
      if (profile === key && !running) detail = ready(key);
    },
    async deleteProfile(key) {
      if (profile === key && running) throw new Error("Pause the bot before deleting its profile.");
      const i = profiles.findIndex((p) => p.key === key);
      if (i < 0) throw new Error("Unknown profile");
      profiles.splice(i, 1);
      localStorage.removeItem(`unibot.rules.${key}.v1`);
      delete captures[key];
      editSettings((s) => delete s.snapshots[key]);
      if (profile === key) {
        profile = profiles[0]?.key ?? "";
        detail = ready(profile);
      }
    },
    async relaunch() {
      location.reload();
    },
    // Rules live in localStorage and captures in memory, so the Rules tab
    // can be tried without the Rust core.
    async normalizeRules(json) {
      if (/"screens?"\s*:/.test(json)) throw new Error("Open older profiles in the desktop app to convert them.");
      return json;
    },
    async loadRules(key) {
      const saved = localStorage.getItem(`unibot.rules.${key}.v1`);
      if (saved) return { json: await this.normalizeRules(saved), revision: revisionOf(saved) };
      const revision = revisionOf(null);
      if (key === "sample-idle-game") {
        return { json: JSON.stringify((await import("../../../profiles/sample-idle-game.json")).default), revision };
      }
      const { starterProfile } = await import("./rules/model");
      const p = profiles.find((x) => x.key === key);
      return { json: JSON.stringify(starterProfile(p ?? { title: key })), revision };
    },
    async saveRules(key, json, expectedRevision) {
      const current = revisionOf(localStorage.getItem(`unibot.rules.${key}.v1`));
      if (expectedRevision !== null && expectedRevision !== current) {
        throw new Error("stale: The rules changed since they were read. Reload them and try again.");
      }
      localStorage.setItem(`unibot.rules.${key}.v1`, json);
      return { revision: revisionOf(json), skipped: [] };
    },
    async rulesRevision(key) {
      return revisionOf(localStorage.getItem(`unibot.rules.${key}.v1`));
    },
    async listSnapshots(key) {
      return captures[key] ?? [];
    },
    async captureSnapshot(key) {
      const { sampleSnapshots } = await import("./rules/snapshots");
      const list = (captures[key] ??= []);
      const sample = sampleSnapshots()[list.length % 4];
      // Real captures are Retina-sized: double the sample so the preview
      // exercises the same point/pixel scaling.
      const img = new Image();
      img.src = sample.url;
      await img.decode();
      const canvas = document.createElement("canvas");
      canvas.width = sample.width * 2;
      canvas.height = sample.height * 2;
      const ctx = canvas.getContext("2d")!;
      ctx.imageSmoothingEnabled = false;
      ctx.drawImage(img, 0, 0, canvas.width, canvas.height);
      const shot = { id: `snap-${Date.now()}`, name: `Capture ${list.length + 1}`, width: sample.width, height: sample.height, url: canvas.toDataURL() };
      list.push(shot);
      return shot;
    },
    async deleteSnapshot(key, id) {
      captures[key] = (captures[key] ?? []).filter((s) => s.id !== id);
    },
    async aiSetup() {
      return aiSetup();
    },
    async hotkey() {
      return { shortcut: hotkey, default: DEFAULT_HOTKEY, error: null };
    },
    async setHotkey(shortcut) {
      if (shortcut === "Super+Space") throw "Cannot use Super+Space: another app may already use it";
      hotkey = shortcut;
      return { shortcut, default: DEFAULT_HOTKEY, error: null };
    },
    async holdHotkey() {},
  };
}

/** The browser preview's stand-in for the app's Connect AI details. */
function aiSetup(): AiSetup {
  const command = "/Applications/Unibot.app/Contents/MacOS/unibot";
  const entry = { command, args: ["mcp"] };
  const block = (key: string, value: object) => JSON.stringify({ [key]: { unibot: value } }, null, 2);
  const support = "~/Library/Application Support";
  const file = (id: string, name: string, path: string, key = "mcpServers", value: object = entry): AiClient => ({
    id,
    name,
    kind: "file",
    text: block(key, value),
    path,
    hint: `Paste the "unibot" entry into "${key}", then restart ${name}.`,
    added: false,
    found: false,
  });
  const terminal = (id: string, name: string, text: string): AiClient => ({
    id,
    name,
    kind: "terminal",
    text,
    path: null,
    hint: "Run this once in a terminal.",
    added: false,
    found: false,
  });
  return {
    command,
    clients: [
      { ...terminal("claude-code", "Claude Code", `claude mcp add --scope user unibot -- ${command} mcp`), found: true },
      { ...file("claude-desktop", "Claude Desktop", `${support}/Claude/claude_desktop_config.json`), added: true, found: true },
      terminal("codex", "Codex CLI", `codex mcp add unibot -- ${command} mcp`),
      terminal("gemini", "Gemini CLI", `gemini mcp add --scope user unibot ${command} mcp`),
      { ...file("vscode", "VS Code", `${support}/Code/User/mcp.json`, "servers", { type: "stdio", ...entry }), found: true },
      file("cursor", "Grok Build (Cursor)", "~/.cursor/mcp.json"),
      file("devin", "Devin Desktop (Windsurf)", "~/.config/devin/mcp_config.json"),
      file("cline", "Cline", `${support}/Code/User/globalStorage/saoudrizwan.claude-dev/settings/cline_mcp_settings.json`),
      file("zed", "Zed", "~/.config/zed/settings.json", "context_servers"),
      file("lm-studio", "LM Studio", "~/.lmstudio/mcp.json"),
      { ...file("other", "Other", ""), path: null, hint: "Most MCP clients take this JSON. Unibot is a local (stdio) server." },
    ],
  };
}

export const backend: Backend = inTauri ? tauriBackend : mockBackend();
export const isMock = !inTauri;
