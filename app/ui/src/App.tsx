import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { backend, isMock, type ActivityEvent, type AiClient, type AiSetup, type Hotkey, type PanelView, type Permission, type Profile } from "./backend";
import { formatHotkey, HotkeyDialog } from "./Hotkey";
import RulesView from "./rules/RulesView";

type Tab = "control" | "rules";

const POLL_MS = 100;
/** macOS draws its traffic lights over the panel (overlay title bar); Windows keeps a normal title bar. */
const overlayTitleBar = !isMock && /Mac/i.test(navigator.userAgent);

function usePanel() {
  const [view, setView] = useState<PanelView | null>(null);
  const [error, setError] = useState<string | null>(null);
  const refresh = useCallback(async () => {
    try {
      setView(await backend.view());
      setError(null);
    } catch (e) {
      setError(String(e));
    }
  }, []);
  useEffect(() => {
    refresh();
    const id = window.setInterval(refresh, POLL_MS);
    return () => window.clearInterval(id);
  }, [refresh]);
  return { view, error, refresh };
}

function formatDuration(total: number) {
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  const pad = (n: number) => n.toString().padStart(2, "0");
  return h > 0 ? `${h}:${pad(m)}:${pad(s)}` : `${pad(m)}:${pad(s)}`;
}

function ProfilePicker({ view, onPick, onEdit, onNew }: {
  view: PanelView;
  onPick: (key: string) => void;
  onEdit: (p: Profile) => void;
  onNew: () => void;
}) {
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const current: Profile = view.profiles.find((p) => p.key === view.profile) ??
    view.profiles[0] ?? { key: "", title: "No profile", subtitle: "Make one with New profile", windowApp: null };
  const locked = !view.canSwitch;

  useEffect(() => {
    if (locked) setOpen(false);
  }, [locked]);
  useEffect(() => {
    if (!open) return;
    const close = (e: MouseEvent) => {
      if (!root.current?.contains(e.target as Node)) setOpen(false);
    };
    const esc = (e: KeyboardEvent) => e.key === "Escape" && setOpen(false);
    window.addEventListener("mousedown", close);
    window.addEventListener("keydown", esc);
    return () => {
      window.removeEventListener("mousedown", close);
      window.removeEventListener("keydown", esc);
    };
  }, [open]);

  return (
    <section className="profile-row" aria-label="Profile">
      <span className="eyebrow">Profile</span>
      <div className="dropdown" ref={root}>
        <button
          className={"dropdown-trigger" + (open ? " open" : "")}
          disabled={locked}
          aria-haspopup="listbox"
          aria-expanded={open}
          title={locked && view.state === "running" ? "Pause to switch profile" : current.subtitle}
          onClick={() => setOpen((o) => !o)}
        >
          <span className="profile-icon small"><ProfileIcon profile={current} /></span>
          <span className="dropdown-label">{current.title}</span>
          {locked && view.state === "running" ? <LockIcon /> : <ChevronIcon />}
        </button>
        {open && (
          <ul className="dropdown-menu" role="listbox">
            {view.profiles.map((p) => {
              const active = p.key === view.profile;
              return (
                <li key={p.key} className="dropdown-row">
                  <button
                    role="option"
                    aria-selected={active}
                    className={"dropdown-item" + (active ? " active" : "")}
                    onClick={() => {
                      setOpen(false);
                      if (!active) onPick(p.key);
                    }}
                  >
                    <span className="profile-icon small"><ProfileIcon profile={p} /></span>
                    <span className="profile-text">
                      <span className="profile-title">{p.title}</span>
                      <span className="profile-sub">{p.subtitle}</span>
                    </span>
                    {active && <CheckIcon />}
                  </button>
                  <button
                    className="row-edit"
                    title={`Edit ${p.title}`}
                    onClick={() => {
                      setOpen(false);
                      onEdit(p);
                    }}
                  >
                    <PencilIcon />
                  </button>
                </li>
              );
            })}
            <li>
              <button
                className="dropdown-item new-profile"
                onClick={() => {
                  setOpen(false);
                  onNew();
                }}
              >
                <span className="profile-icon small">＋</span>
                <span className="profile-text">
                  <span className="profile-title">New profile</span>
                  <span className="profile-sub">Colour rules for any game window</span>
                </span>
              </button>
            </li>
          </ul>
        )}
      </div>
    </section>
  );
}

/** Create a colour-rule profile, or rename / retarget / delete one. */
function ProfileDialog({ edit, selected, running, onClose, onDone }: {
  edit?: Profile;
  selected: boolean;
  running: boolean;
  onClose: () => void;
  onDone: () => void;
}) {
  const [title, setTitle] = useState(edit?.title ?? "");
  const [app, setApp] = useState(edit?.windowApp ?? "");
  const [apps, setApps] = useState<string[]>([]);
  const [loadingApps, setLoadingApps] = useState(true);
  const [other, setOther] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [armed, setArmed] = useState(false);
  const locked = selected && running;

  const loadApps = useCallback(async () => {
    setLoadingApps(true);
    try {
      const list = await backend.listWindows();
      setApps(list);
      setApp((cur) => cur || (list[0] ?? ""));
    } catch (e) {
      setError(String(e));
    } finally {
      setLoadingApps(false);
    }
  }, []);
  useEffect(() => {
    loadApps();
  }, [loadApps]);
  useEffect(() => {
    if (!armed) return;
    const t = window.setTimeout(() => setArmed(false), 3000);
    return () => window.clearTimeout(t);
  }, [armed]);
  useEffect(() => {
    const esc = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    window.addEventListener("keydown", esc);
    return () => window.removeEventListener("keydown", esc);
  }, [onClose]);

  const options = app && !apps.includes(app) ? [app, ...apps] : apps;
  const run = async (f: () => Promise<unknown>) => {
    setBusy(true);
    setError(null);
    try {
      await f();
      onDone();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };
  const save = () =>
    run(() => (edit ? backend.updateProfile(edit.key, title, app) : backend.createProfile(title, app)));

  return (
    <div className="modal-backdrop" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <form
        className="modal"
        onSubmit={(e) => {
          e.preventDefault();
          save();
        }}
      >
        <h2>{edit ? `Edit ${edit.title}` : "New profile"}</h2>
        <p className="modal-sub">
          {edit
            ? "Its rules and snapshots stay the same."
            : "A profile clicks by colour rules you build in the Rules tab. No code needed."}
        </p>
        <label className="modal-field">
          <span>Name</span>
          <input autoFocus value={title} placeholder="e.g. My idle game" onChange={(e) => setTitle(e.target.value)} />
        </label>
        <label className="modal-field">
          <span>Game window</span>
          {other ? (
            <input value={app} placeholder="App name, e.g. Safari" onChange={(e) => setApp(e.target.value)} />
          ) : (
            <div className="modal-row">
              <select
                value={app}
                disabled={loadingApps}
                aria-busy={loadingApps}
                onChange={(e) => (e.target.value === "__other" ? (setOther(true), setApp("")) : setApp(e.target.value))}
              >
                {loadingApps && options.length === 0 && <option value="">Looking for windows…</option>}
                {!loadingApps && options.length === 0 && <option value="">No windows found</option>}
                {options.map((a) => (
                  <option key={a} value={a}>{a}</option>
                ))}
                <option value="__other">Type another app…</option>
              </select>
              <button
                type="button"
                className="btn-small"
                title="Look for windows again"
                onClick={loadApps}
                disabled={loadingApps}
              >
                {loadingApps ? (
                  <>
                    <span className="spinner" aria-hidden="true" /> Looking…
                  </>
                ) : (
                  "Refresh"
                )}
              </button>
            </div>
          )}
          <small>
            The app whose window Unibot watches and clicks. Open it first so it is listed.
          </small>
        </label>
        {locked && <div className="modal-error">Pause the bot to edit the profile it is running.</div>}
        {error && <div className="modal-error">{error}</div>}
        <div className="modal-actions">
          {edit && (
            <button
              type="button"
              className={"btn-small danger" + (armed ? " armed" : "")}
              disabled={busy || locked}
              onClick={() => (armed ? run(() => backend.deleteProfile(edit.key)) : setArmed(true))}
            >
              {armed ? "Click again to delete rules and snapshots" : "Delete profile"}
            </button>
          )}
          <span className="spacer" />
          <button type="button" className="btn-small" onClick={onClose}>
            Cancel
          </button>
          <button type="submit" className="btn-small primary-blue" disabled={busy || locked || !title.trim() || !app.trim()}>
            {edit ? "Save" : "Create profile"}
          </button>
        </div>
      </form>
    </div>
  );
}

const AI_CLIENT_KEY = "unibot.ai.client";

/** The client to show first: the last one picked, else one already set up or installed. */
function firstClient(clients: AiClient[]) {
  const last = localStorage.getItem(AI_CLIENT_KEY);
  return (
    clients.find((c) => c.id === last) ??
    clients.find((c) => c.added) ??
    clients.find((c) => c.found) ??
    clients[0]
  );
}

/**
 * Connect an AI client to `unibot mcp`, with this app's real path filled in.
 * Unibot only shows the steps: the user copies them into their client.
 */
function ConnectAiDialog({ onClose }: { onClose: () => void }) {
  const [setup, setSetup] = useState<AiSetup | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [copied, setCopied] = useState<string | null>(null);
  const [pick, setPick] = useState<string | null>(null);
  useEffect(() => {
    backend
      .aiSetup()
      .then((s) => {
        setSetup(s);
        setPick(firstClient(s.clients)?.id ?? null);
      })
      .catch((e) => setError(String(e)));
  }, []);
  useEffect(() => {
    const esc = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    window.addEventListener("keydown", esc);
    return () => window.removeEventListener("keydown", esc);
  }, [onClose]);
  const copy = (what: string, text: string) => {
    navigator.clipboard
      ?.writeText(text)
      .then(() => setCopied(what))
      .catch(() => setError("Cannot copy: select the text and copy it instead."));
  };
  const choose = (id: string) => {
    setPick(id);
    setCopied(null);
    localStorage.setItem(AI_CLIENT_KEY, id);
  };
  const client = setup?.clients.find((c) => c.id === pick);

  return (
    <div className="modal-backdrop" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className="modal connect-ai" role="dialog" aria-label="Connect AI">
        <h2>Connect AI</h2>
        <p className="modal-sub">
          An AI assistant can read and edit your profiles and rules, capture the game window, and test rules on snapshots.
          It cannot click: only Unibot clicks, and only after you press Run. Everything stays on this computer.
        </p>
        {!setup && !error && <p className="modal-sub">Loading…</p>}
        {setup && (
          <>
            <div className="ai-picker" role="radiogroup" aria-label="AI client">
              {setup.clients.map((c) => (
                <button
                  key={c.id}
                  type="button"
                  role="radio"
                  aria-checked={c.id === pick}
                  className={"ai-chip" + (c.id === pick ? " on" : "")}
                  title={c.added ? "Already set up" : c.found ? "Found on this computer" : undefined}
                  onClick={() => choose(c.id)}
                >
                  {c.name}
                  {c.added ? <span className="ai-mark added">✓</span> : c.found && <span className="ai-mark found" />}
                </button>
              ))}
            </div>
            {setup.clients.some((c) => c.added || c.found) && (
              <p className="ai-legend">
                <span>
                  <span className="ai-mark added">✓</span> set up
                </span>
                <span>
                  <span className="ai-mark found" /> on this computer
                </span>
              </p>
            )}
            {client && (
              <section className="ai-client" aria-label={client.name}>
                <h3>
                  {client.name}
                  {client.added && <span className="ai-done"> · already set up</span>}
                </h3>
                {client.path && (
                  <div className="ai-path">
                    <code>{client.path}</code>
                    <button type="button" className="btn-small" onClick={() => copy("path", client.path!)}>
                      {copied === "path" ? "Copied" : "Copy path"}
                    </button>
                  </div>
                )}
                <pre className="ai-code">{client.text}</pre>
                <p className="modal-sub ai-hint">{client.hint}</p>
                <div className="modal-actions">
                  <button type="button" className="btn-small primary-blue" onClick={() => copy("text", client.text)}>
                    {copied === "text" ? "Copied" : client.kind === "terminal" ? "Copy command" : "Copy JSON"}
                  </button>
                </div>
              </section>
            )}
          </>
        )}
        {error && <div className="modal-error">{error}</div>}
        <div className="modal-actions">
          <span className="spacer" />
          <button type="button" className="btn-small" onClick={onClose}>
            Done
          </button>
        </div>
      </div>
    </div>
  );
}

function ago(secs: number) {
  if (secs < 60) return `${secs}s`;
  const m = Math.floor(secs / 60);
  return m < 60 ? `${m}m ${secs % 60}s` : `${Math.floor(m / 60)}h ${m % 60}m`;
}

/** Shown while running with no click for 3 minutes: the bot may be stuck. */
function StuckBanner({ view, onCapture }: { view: PanelView; onCapture: () => Promise<void> }) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  if (!view.activity.stuck) return null;
  return (
    <section className="card stuck" role="alert">
      <div className="permission-head">
        <ShieldIcon />
        <b>No clicks for {ago(view.activity.sinceLast ?? 0)}</b>
      </div>
      <p>The game may be on a screen none of your rules handle. Capture it and add a rule for it.</p>
      {error && <p className="stuck-error">{error}</p>}
      <div className="permission-actions">
        <button
          className="btn-small primary"
          disabled={busy}
          onClick={async () => {
            setBusy(true);
            setError(null);
            try {
              await onCapture();
            } catch (e) {
              setError(String(e));
            } finally {
              setBusy(false);
            }
          }}
        >
          {busy ? "Capturing…" : "Capture now"}
        </button>
      </div>
    </section>
  );
}

const clock = (ms: number) => new Date(ms).toLocaleTimeString([], { hour12: false });

function LogRow({ e }: { e: ActivityEvent }) {
  return (
    <li className={"log-row log-" + e.kind}>
      <span className="log-time">{clock(e.atMs)}</span>
      <span className="log-text">{e.text}</span>
    </li>
  );
}

function ActivityCard({ view }: { view: PanelView }) {
  const a = view.activity;
  const top = a.rules[0]?.count ?? 1;
  const previewOnly = view.preview;
  return (
    <section className="card activity">
      <div className="metrics">
        <div className="metric">
          <b>{a.total}</b>
          <span>{previewOnly ? "clicks (preview sends none)" : "clicks"}</span>
        </div>
        <div className="metric">
          <b>{a.perMinute}</b>
          <span>last minute</span>
        </div>
        <div className="metric">
          <b>{a.sinceLast === null ? "—" : ago(a.sinceLast)}</b>
          <span>since last click</span>
        </div>
      </div>
      {a.rules.length > 0 && (
        <ul className="rule-bars">
          {a.rules.slice(0, 6).map((r) => (
            <li key={r.rule}>
              <span className="bar-name" title={r.rule}>{r.rule}</span>
              <span className="bar-track">
                <span className="bar-fill" style={{ width: `${Math.max(4, (r.count / top) * 100)}%` }} />
              </span>
              <span className="bar-count">×{r.count}</span>
            </li>
          ))}
        </ul>
      )}
      <div className="section-head">
        <span className="eyebrow">Log</span>
        <span className="hint">latest {a.log.length} of 50</span>
      </div>
      {a.log.length === 0 ? (
        <div className="empty small">Press Run. Clicks, matches and errors show up here.</div>
      ) : (
        <ol className="log">
          {a.log.map((e, i) => (
            <LogRow key={`${e.atMs}-${i}`} e={e} />
          ))}
        </ol>
      )}
    </section>
  );
}

/** One full-width bar: state, run time and what the bot sees, with the profile picker on the right. */
function StatusCard({ view, refresh, children }: { view: PanelView; refresh: () => Promise<void>; children: ReactNode }) {
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState("");
  const toggleIndicators = async (enabled: boolean) => {
    setSaving(true);
    setSaveError("");
    try {
      await backend.setClickIndicators(enabled);
      await refresh();
    } catch (error) {
      setSaveError(`Could not save click indicators. ${error}`);
    } finally {
      setSaving(false);
    }
  };
  const label = { running: "Running", paused: "Paused", stopping: "Stopping…" }[view.state];
  return (
    <section className={`card status status-${view.state}`}>
      <div className="status-main">
        <div className="status-row">
          <span className="status-pill">
            <span className="dot" />
            {label}
          </span>
          <span className="runtime" title="Time spent running">
            <ClockIcon /> {formatDuration(view.runSeconds)}
          </span>
          <label className="indicator-switch" title={view.preview ? "Mark preview targets with a dashed amber ring" : "Mark clicks with a green ring on the target window"}>
            <input type="checkbox" role="switch" checked={view.showClickIndicators} disabled={saving}
              onChange={(event) => toggleIndicators(event.currentTarget.checked)} />
            Show click indicators
          </label>
        </div>
        {saveError && <p role="alert" className="modal-error">{saveError}</p>}
        <p className="detail">{view.state === "stopping" ? "Stopping the bot…" : view.detail}</p>
      </div>
      {children && <div className="status-side">{children}</div>}
    </section>
  );
}

/** Missing macOS permissions the selected profile needs to Run. */
function missingPermissions(view: PanelView): Permission[] {
  const p = view.permissions;
  const out: Permission[] = [];
  if (!p.screenRecording) out.push("screen-recording");
  if (p.accessibilityNeeded && !p.accessibility) out.push("accessibility");
  return out;
}

function permissionText(kind: Permission, app: string): { title: string; why: string; page: string; after: string } {
  return kind === "accessibility"
    ? {
        title: `Allow ${app} to click`,
        why: "Live mode sends clicks to the game, which macOS only allows for apps under Accessibility.",
        page: "Accessibility",
        after: "This card goes away by itself once it is on. Then press Run.",
      }
    : {
        title: `Allow ${app} to see the game`,
        why: `${app} reads the game window's pixels, which macOS only allows for apps under Screen & System Audio Recording.`,
        page: "Screen & System Audio Recording",
        after: `macOS applies this after a restart, so press Restart ${app} once it is on.`,
      };
}

function PermissionCard({
  kind,
  app,
  onOpen,
  onRelaunch,
}: {
  kind: Permission;
  app: string;
  onOpen: () => void;
  onRelaunch: () => void;
}) {
  const t = permissionText(kind, app);
  return (
    <section className="card permission" role="alert">
      <div className="permission-head">
        <ShieldIcon />
        <b>{t.title}</b>
      </div>
      <p>{t.why}</p>
      <ol>
        <li>
          Press <b>Open {t.page} settings</b>. macOS may also ask you directly.
        </li>
        <li>
          Turn on <b>{app}</b> in the list. If it is missing, press <b>+</b> and choose {app}.
        </li>
        <li>{t.after}</li>
      </ol>
      <div className="permission-actions">
        <button className="btn-small primary" onClick={onOpen}>
          Open {t.page} settings
        </button>
        {kind === "screen-recording" && (
          <button className="btn-small" onClick={onRelaunch}>
            Restart {app}
          </button>
        )}
      </div>
    </section>
  );
}

/**
 * A tooltip that shows the hotkey as a key cap. Unlike `title`, it also shows
 * on a disabled button, which is where one of Run and Pause always is.
 */
function Tip({ text, keys, children }: { text: string; keys: string; children: ReactNode }) {
  return (
    <span className="tip-wrap">
      {children}
      <span className="tip" role="tooltip">
        {text}
        {keys && <kbd>{keys}</kbd>}
      </span>
    </span>
  );
}

/** Run and Pause as icon buttons in the header, so both tabs can use them. */
function RunButtons({ view, hotkey, onRun, onPause }: { view: PanelView; hotkey: string; onRun: () => void; onPause: () => void }) {
  const blocked = missingPermissions(view).length > 0;
  const keys = hotkey ? formatHotkey(hotkey) : "";
  const runHint = blocked
    ? "Allow the missing permission on the Control tab first"
    : view.state === "running"
      ? "Running"
      : view.canRun
        ? "Run"
        : view.profiles.length
          ? "Cannot run right now"
          : "Make a profile first";
  return (
    <div className="run-buttons">
      <Tip text={runHint} keys={keys}>
        <button className="icon-btn icon-run" aria-label="Run" aria-keyshortcuts={hotkey || undefined} disabled={!view.canRun || blocked} onClick={onRun}>
          <PlayIcon />
        </button>
      </Tip>
      <Tip text={view.canPause ? "Pause" : "Not running"} keys={keys}>
        <button className="icon-btn icon-pause" aria-label="Pause" aria-keyshortcuts={hotkey || undefined} disabled={!view.canPause} onClick={onPause}>
          <PauseIcon />
        </button>
      </Tip>
    </div>
  );
}

export default function App() {
  const { view, error, refresh } = usePanel();
  const [tab, setTab] = useState<Tab>(() => (new URLSearchParams(location.search).has("rules") ? "rules" : "control"));
  const [dialog, setDialog] = useState<{ edit?: Profile } | null>(null);
  const [connectAi, setConnectAi] = useState(false);
  const [hotkey, setHotkey] = useState<Hotkey | null>(null);
  const [hotkeyOpen, setHotkeyOpen] = useState(false);
  useEffect(() => {
    backend.hotkey().then(setHotkey).catch(() => {});
  }, []);
  const picked = useRef(false);
  const pickTab = (t: Tab) => {
    picked.current = true;
    setTab(t);
    backend.saveTab(t).catch(() => {});
  };
  // Reopen the tab that was open last time, unless the user already picked one.
  useEffect(() => {
    if (new URLSearchParams(location.search).has("rules")) return;
    backend
      .settings()
      .then((s) => {
        if (picked.current || (s.lastTab !== "rules" && s.lastTab !== "control")) return;
        setTab(s.lastTab);
      })
      .catch(() => {});
  }, []);
  const act = useCallback(
    async (f: () => Promise<unknown>) => {
      await f();
      refresh();
    },
    [refresh],
  );

  if (!view) {
    return <div className="loading">{error ? `Cannot reach Unibot: ${error}` : "Starting Unibot…"}</div>;
  }

  return (
    <main className={"panel wide" + (overlayTitleBar ? " native" : "") + (tab === "control" ? " control-view" : "")}>
      {/* On macOS the window uses an overlay title bar: this strip sits beside
          the traffic lights and lets the window be dragged. Windows keeps its
          normal title bar. */}
      {overlayTitleBar && <div className="titlebar" data-tauri-drag-region />}
      <header className="top" data-tauri-drag-region>
        <div className={"brand" + (view.appName !== "Unibot" ? " dev" : "")}>
          <span className="logo">
            <BotIcon />
          </span>
          <span className="brand-text">Unibot</span>
          {view.appName !== "Unibot" && (
            <span className="dev-badge" title={`${view.appName}: a local build, not the released app`}>
              Dev
            </span>
          )}
        </div>
        <nav className="tabs" aria-label="View">
          <button className={tab === "control" ? "on" : ""} onClick={() => pickTab("control")}>Control</button>
          <button className={tab === "rules" ? "on" : ""} onClick={() => pickTab("rules")}>Rules</button>
        </nav>
        <div className="top-actions">
          <button className="icon-btn ai-btn" title="Connect AI: let Claude write and test rules" aria-label="Connect AI" onClick={() => setConnectAi(true)}>
            <SparkIcon />
          </button>
          <button
            className={"icon-btn hotkey-btn" + (hotkey?.error ? " warn" : "")}
            title={hotkey?.error ?? (hotkey?.shortcut ? `Hotkey: ${formatHotkey(hotkey.shortcut)} runs or pauses from any app` : "Set a Run / Pause hotkey")}
            aria-label="Hotkey"
            onClick={() => setHotkeyOpen(true)}
          >
            <KeyboardIcon />
          </button>
          <RunButtons view={view} hotkey={hotkey?.error ? "" : (hotkey?.shortcut ?? "")} onRun={() => act(() => backend.run())} onPause={() => act(() => backend.pause())} />
          {view.preview && (
            <span className="mode mode-preview" title="Preview: no clicks are sent">
              Preview<span className="mode-more"> · no clicks</span>
            </span>
          )}
        </div>
      </header>

      {connectAi && <ConnectAiDialog onClose={() => setConnectAi(false)} />}
      {hotkeyOpen && <HotkeyDialog onClose={() => setHotkeyOpen(false)} onChange={setHotkey} />}
      {tab === "rules" ? (
        view.profiles.length ? (
          <RulesView key={view.profile} owner={view.profiles.find((p) => p.key === view.profile) ?? view.profiles[0]} />
        ) : (
          <section className="rules"><div className="empty">Make a profile first: open the Control tab and pick New profile.</div></section>
        )
      ) : (
        <div className="control">
          {dialog && (
            <ProfileDialog
              edit={dialog.edit}
              selected={dialog.edit?.key === view.profile}
              running={view.state === "running"}
              onClose={() => setDialog(null)}
              onDone={() => {
                setDialog(null);
                refresh();
              }}
            />
          )}
          <StatusCard view={view} refresh={refresh}>
            <ProfilePicker
              view={view}
              onPick={(key) => act(() => backend.selectProfile(key))}
              onEdit={(p) => setDialog({ edit: p })}
              onNew={() => setDialog({})}
            />
          </StatusCard>
          {missingPermissions(view).map((kind) => (
            <PermissionCard
              key={kind}
              kind={kind}
              app={view.appName}
              onOpen={() => act(() => backend.openPermission(kind))}
              onRelaunch={() => act(() => backend.relaunch())}
            />
          ))}
          <StuckBanner
            view={view}
            onCapture={async () => {
              await backend.captureSnapshot(view.profile);
              pickTab("rules");
            }}
          />
          <ActivityCard view={view} />
          {isMock && <div className="mock-note">Browser preview · simulated data</div>}
        </div>
      )}
    </main>
  );
}

/* ---------- icons (inline so the panel works offline) ---------- */
const svg = { width: 16, height: 16, viewBox: "0 0 24 24", fill: "none", stroke: "currentColor", strokeWidth: 2, strokeLinecap: "round" as const, strokeLinejoin: "round" as const };
const PlayIcon = () => (<svg {...svg}><path d="M7 4.5v15l12-7.5z" fill="currentColor" /></svg>);
const PauseIcon = () => (<svg {...svg}><rect x="6" y="4.5" width="4" height="15" rx="1" fill="currentColor" /><rect x="14" y="4.5" width="4" height="15" rx="1" fill="currentColor" /></svg>);
const LockIcon = () => (<svg {...svg} width={12} height={12}><rect x="5" y="11" width="14" height="10" rx="2" /><path d="M8 11V7a4 4 0 0 1 8 0v4" /></svg>);
const ClockIcon = () => (<svg {...svg} width={13} height={13}><circle cx="12" cy="12" r="9" /><path d="M12 7v5l3 2" /></svg>);
const BotIcon = () => (<svg {...svg} width={18} height={18}><rect x="4" y="8" width="16" height="12" rx="3" /><path d="M12 4v4M9 14h.01M15 14h.01" /></svg>);
const KeyboardIcon = () => (<svg {...svg} width={16} height={16}><rect x="2.5" y="6" width="19" height="12" rx="2" /><path d="M6.5 10h.01M10 10h.01M13.5 10h.01M17 10h.01M8 14h8" /></svg>);
const SparkIcon = () => (<svg {...svg} width={16} height={16}><path d="M12 3v4M12 17v4M3 12h4M17 12h4M6 6l2.5 2.5M15.5 15.5 18 18M18 6l-2.5 2.5M8.5 15.5 6 18" /></svg>);
const PencilIcon = () => (<svg {...svg} width={13} height={13}><path d="M4 20h4L19 9l-4-4L4 16v4Z" /><path d="m13.5 6.5 4 4" /></svg>);
const ProfileIcon = ({ profile }: { profile: Profile }) =>
  <span className="letter-icon">{profile.title.trim().charAt(0).toUpperCase() || "?"}</span>;
const ShieldIcon = () => (<svg {...svg} width={18} height={18}><path d="M12 3 4.5 6v5.5c0 4.6 3.2 8.2 7.5 9.5 4.3-1.3 7.5-4.9 7.5-9.5V6L12 3Z" /><path d="M12 8v4.5M12 16h.01" /></svg>);
const ChevronIcon = () => (<svg {...svg} width={14} height={14}><path d="m6 9 6 6 6-6" /></svg>);
const CheckIcon = () => (<svg {...svg} width={14} height={14}><path d="M5 12.5 10 17l9-10" /></svg>);
