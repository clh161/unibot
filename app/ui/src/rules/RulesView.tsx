import { createContext, useContext, useEffect, useMemo, useRef, useState, type PointerEvent as ReactPointerEvent } from "react";
import { backend, isMock, isStale, type Profile } from "../backend";
import {
  MAX_TEMPLATE_SIDE, checkItems, clickChoices, clickFrom, clickIndex, withIds, colorAt, enginePick, evaluate, evaluateRule, explainCheck, explainRule, starterProfile, toleranceFix, hex, newRule, DEFAULT_WAIT_MS, parseHex, reshapeRect, withColor, withRect, round4, uid, ruleVerdict, screenVerdict,
  type Template, type After, type Check, type Handle, type Rect, type Frame, type Outcome, type Pt, type RGB, type Rule, type RuleProfile, type RuleResult,
} from "./model";
import { SNAP_H, SNAP_W, blankSnapshot, decodeSnapshot, sampleSnapshots, type Snapshot } from "./snapshots";
import "./rules.css";

/** "area" redraws the focused region's area; "color" re-picks the focused check's colour from the snapshot. */
type Tool = "template" | "pick" | "region" | "target" | "color" | "area" | null;
type Sel = { kind: "rule" | "screen"; id: string };

/**
 * Two-step confirm for destructive buttons. The macOS webview ignores
 * window.confirm (it returns false), so the first press arms the button and a
 * second press within 3 s does the action.
 */
function useArm() {
  const [armed, setArmed] = useState<string | null>(null);
  useEffect(() => {
    if (!armed) return;
    const t = window.setTimeout(() => setArmed(null), 3000);
    return () => window.clearTimeout(t);
  }, [armed]);
  return {
    armed,
    press(id: string, action: () => void) {
      if (armed === id) {
        setArmed(null);
        action();
      } else {
        setArmed(id);
      }
    },
  };
}

/** Game colours drift a little between frames; exact matches miss too often. */
const DEFAULT_TOLERANCE = 0;

/** The current snapshot's window size in points, for X/Y shown in the editor. */
const SizeCtx = createContext({ w: SNAP_W, h: SNAP_H });
function useGeo() {
  const { w, h } = useContext(SizeCtx);
  return {
    w,
    h,
    /** Window points, as the cursor readout shows them. */
    px: (pt: Pt) => ({ x: Math.floor(pt.x * w), y: Math.floor(pt.y * h) }),
    snapPoint: (x: number, y: number): Pt => ({ x: round4((x + 0.5) / w), y: round4((y + 0.5) / h) }),
  };
}

/** Remount per panel profile (key={owner.key}) so each keeps its own rules. */
export default function RulesView({ owner }: { owner: Profile }) {
  const profileKey = owner.key;
  const [loaded, setLoaded] = useState<{ profile: RuleProfile; revision: string } | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  useEffect(() => {
    backend
      .loadRules(profileKey)
      .then(({ json, revision }) => setLoaded({ profile: JSON.parse(json) as RuleProfile, revision }))
      .catch((e) => setLoadError(String(e)));
  }, [profileKey]);
  if (!loaded) {
    return <section className="rules"><div className="empty">{loadError ? `Cannot load rules: ${loadError}` : "Loading rules…"}</div></section>;
  }
  return <Editor owner={owner} initial={loaded.profile} initialRevision={loaded.revision} />;
}

/** How often the Rules tab looks for changes made outside it (an AI client). */
export const OUTSIDE_POLL_MS = 1000;

function Editor({ owner, initial, initialRevision }: { owner: Profile; initial: RuleProfile; initialRevision: string }) {
  const profileKey = owner.key;
  // The browser preview's sample profile comes with drawn sample snapshots.
  const demo = isMock && profileKey === "sample-idle-game";
  const samples = useMemo(() => (demo ? sampleSnapshots() : []), [demo]);
  const [captured, setCaptured] = useState<Snapshot[]>([]);
  const [capturing, setCapturing] = useState(false);
  const [snapError, setSnapError] = useState<string | null>(null);
  const snapshots = useMemo(() => {
    const list = [...samples, ...captured];
    return list.length ? list : [blankSnapshot()];
  }, [samples, captured]);
  const [profile, setProfile] = useState<RuleProfile>(initial);
  const [snapId, setSnapIdState] = useState(demo ? "bounty" : "");
  /** Show a snapshot and remember it for this profile's next visit. */
  const setSnapId = (id: string) => {
    setSnapIdState(id);
    if (!demo) backend.saveSnapshotChoice(profileKey, id || null).catch(() => {});
  };
  const [save, setSave] = useState<{ error?: string; skipped: string[] }>({ skipped: [] });
  const reset = useArm();
  const [sel, setSel] = useState<Sel>({ kind: "rule", id: initial.rules[0]?.id ?? "" });
  const [focus, setFocus] = useState<number | null>(null);
  const [tool, setTool] = useState<Tool>(null);
  const [showJson, setShowJson] = useState(false);

  // Save shortly after each edit; the bot reads this file when Run is pressed.
  // Each save names the revision it started from, so a change made outside
  // the tab (an AI client through `unibot mcp`) is never silently overwritten.
  const revision = useRef<string | null>(initialRevision);
  const skipSave = useRef(true);
  const edits = useRef(0);
  const savedEdits = useRef(0);
  const saving = useRef(0);
  const [conflict, setConflictState] = useState(false);
  const conflictRef = useRef(false);
  const setConflict = (on: boolean) => {
    conflictRef.current = on;
    setConflictState(on);
  };
  const [outside, setOutside] = useState(false);
  const dirty = () => edits.current !== savedEdits.current;
  const current = useRef(profile);
  current.current = profile;
  const saveNow = (rules: RuleProfile, edit: number) => {
    saving.current++;
    backend
      .saveRules(profileKey, JSON.stringify(rules), revision.current)
      .then((r) => {
        revision.current = r.revision;
        savedEdits.current = Math.max(savedEdits.current, edit);
        setOutside(false);
        setSave({ skipped: r.skipped });
      })
      .catch((e) => (isStale(e) ? setConflict(true) : setSave({ error: String(e), skipped: [] })))
      .finally(() => saving.current--);
  };
  useEffect(() => {
    if (skipSave.current) {
      skipSave.current = false;
      return;
    }
    const edit = ++edits.current;
    // While the user decides between their edits and the outside change,
    // keep counting edits but save nothing.
    if (conflictRef.current) return;
    const t = window.setTimeout(() => saveNow(profile, edit), 300);
    return () => window.clearTimeout(t);
    // saveNow only reads refs and stable setters.
  }, [profileKey, profile]);

  /**
   * Replace the editor's rules with the saved file, without saving it back.
   * Unless `force`, gives up if the user edited meanwhile. Returns whether
   * the rules shown changed.
   */
  const loadSaved = async (force: boolean) => {
    const { json, revision: r } = await backend.loadRules(profileKey);
    if (!force && (dirty() || saving.current)) return false;
    revision.current = r;
    savedEdits.current = edits.current;
    setSave({ skipped: [] });
    // The same rules (only reformatted): keep the editor as it is.
    if (JSON.stringify(JSON.parse(json)) === JSON.stringify(current.current)) return false;
    skipSave.current = true;
    setProfile(JSON.parse(json) as RuleProfile);
    return true;
  };
  // Pick up changes saved outside the tab: load them when there are no
  // unsaved edits here, otherwise ask which copy to keep.
  useEffect(() => {
    if (conflict) return;
    let live = true;
    const id = window.setInterval(async () => {
      if (saving.current) return;
      const current = await backend.rulesRevision(profileKey).catch(() => null);
      if (!live || current === null || current === revision.current || saving.current) return;
      if (dirty()) {
        setConflict(true);
        return;
      }
      const changed = await loadSaved(false).catch(() => false);
      if (live && changed) setOutside(true);
    }, OUTSIDE_POLL_MS);
    return () => {
      live = false;
      window.clearInterval(id);
    };
    // loadSaved only reads refs and stable setters.
  }, [profileKey, conflict]);
  const keepTheirs = () => {
    loadSaved(true)
      .then(() => setConflict(false))
      .catch((e) => setSave({ error: String(e), skipped: [] }));
  };
  const keepMine = () => {
    // Save over the outside change; it stays in the backups.
    revision.current = null;
    setConflict(false);
    saveNow(current.current, edits.current);
  };

  useEffect(() => {
    let live = true;
    const remembered = backend
      .settings()
      .then((s) => s.snapshots[profileKey] ?? null)
      .catch(() => null);
    backend
      .listSnapshots(profileKey)
      .then((list) => Promise.all(list.map(decodeSnapshot)))
      .then(async (list) => {
        const saved = await remembered;
        if (!live) return;
        setCaptured(list);
        // The snapshot shown last time, else the newest one.
        const pick = list.find((s) => s.id === saved) ?? list[list.length - 1];
        if (pick) setSnapIdState((cur) => cur || pick.id);
      })
      .catch((e) => live && setSnapError(String(e)));
    return () => {
      live = false;
    };
  }, [profileKey]);

  const capture = async () => {
    setCapturing(true);
    setSnapError(null);
    try {
      const shot = await decodeSnapshot(await backend.captureSnapshot(profileKey));
      setCaptured((list) => [...list, shot]);
      setSnapId(shot.id);
    } catch (e) {
      setSnapError(String(e));
    } finally {
      setCapturing(false);
    }
  };
  const removeSnapshot = async (id: string) => {
    try {
      await backend.deleteSnapshot(profileKey, id);
      setCaptured((list) => list.filter((s) => s.id !== id));
    } catch (e) {
      setSnapError(String(e));
    }
  };
  useEffect(() => {
    const esc = (e: KeyboardEvent) => e.key === "Escape" && setTool(null);
    window.addEventListener("keydown", esc);
    return () => window.removeEventListener("keydown", esc);
  }, []);

  const snap = snapshots.find((s) => s.id === snapId) ?? snapshots[0];
  const frame = snap.frame;
  const winner = enginePick(frame, profile);
  const rule = sel.kind === "rule" ? profile.rules.find((r) => r.id === sel.id) : undefined;
  const screen = sel.kind === "screen" ? profile.screens.find((s) => s.id === sel.id) : undefined;
  const items: Check[] = rule ? checkItems(rule.when) : screen ? checkItems(screen.check) : [];

  const updateRule = (id: string, f: (r: Rule) => Rule) =>
    setProfile((p) => ({ ...p, rules: p.rules.map((r) => (r.id === id ? f(r) : r)) }));
  const setItems = (next: Check[]) => {
    if (rule) updateRule(rule.id, (r) => ({ ...r, when: { all: next } }));
    if (screen) {
      setProfile((p) => ({
        ...p,
        screens: p.screens.map((s) => (s.id === screen.id ? { ...s, check: { all: next } } : s)),
      }));
    }
  };
  const addItem = (c: Check) => {
    // Pixels and regions get an id so "Click where found" can name them.
    const next = rule ? withIds([...items, c]) : [...items, c];
    setItems(next);
    setFocus(items.length);
    // A rule's first region usually means "click that thing wherever it is".
    if (rule && ("region" in c || "template" in c) && !items.some((x) => "region" in x || "template" in x) && "fixed" in rule.do.click.target) {
      updateRule(rule.id, (r) => clickFrom({ ...r, when: { all: next } }, items.length));
    }
  };
  const reshape = (rect: Rect) => {
    if (focus !== null && items[focus]) setItems(items.map((x, j) => (j === focus ? withRect(x, rect) : x)));
    setTool(null);
  };
  const recolor = (rgb: RGB) => {
    if (focus !== null && items[focus]) setItems(items.map((x, j) => (j === focus ? withColor(x, rgb) : x)));
    setTool(null);
  };

  const select = (next: Sel) => {
    setSel(next);
    setFocus(null);
    setTool(null);
  };

  return (
    <SizeCtx.Provider value={{ w: snap.width, h: snap.height }}>
    <section className="rules">
      <div className="rules-bar">
        <div className="rules-title">
          <span className="eyebrow">Rule profile</span>
          <input
            className="name-input big"
            value={profile.name}
            onChange={(e) => setProfile({ ...profile, name: e.target.value })}
          />
        </div>
        <div className={"engine-pick" + (winner ? " hit" : "")}>
          <span className="dot" />
          {winner ? (
            <>On this snapshot the bot would click <b>{profile.rules.find((r) => r.id === winner)?.name}</b></>
          ) : (
            <>On this snapshot no rule matches, so the bot waits</>
          )}
        </div>
        <div className="bar-actions">
          <button className="chip-btn" onClick={() => setShowJson(true)}>JSON</button>
          <button
            className={"chip-btn" + (reset.armed ? " danger-armed" : "")}
            title="Remove every rule and screen from this profile"
            onClick={() =>
              reset.press("reset", () => {
                const p = starterProfile(owner);
                setProfile(p);
                select({ kind: "rule", id: p.rules[0]?.id ?? "" });
              })
            }
          >
            {reset.armed ? "Click again to reset" : "Reset"}
          </button>
        </div>
      </div>

      <div className="rules-grid">
        <RuleList
          profile={profile}
          frame={frame}
          winner={winner}
          sel={sel}
          onSelect={select}
          setProfile={setProfile}
        />

        <div className="stage-col">
          <SnapshotStrip
            snapshots={snapshots}
            profile={profile}
            current={snap.id}
            onPick={setSnapId}
            sel={sel}
            capturing={capturing}
            onCapture={capture}
            onDelete={removeSnapshot}
          />
          {snapError && <div className="snap-error">{snapError}</div>}
          <Stage
            snap={snap}
            items={items}
            focus={focus}
            tool={tool}
            setTool={setTool}
            rule={rule}
            ruleResult={rule ? evaluateRule(frame, rule, profile) : undefined}
            profile={profile}
            onFocus={setFocus}
            onAdd={addItem}
            onRecolor={recolor}
            onReshape={reshape}
            onTarget={(pt) => rule && updateRule(rule.id, (r) => ({ ...r, do: { click: { target: { fixed: pt } } } }))}
          />
        </div>

        <div className="editor-col">
          {rule && (
            <RuleEditor
              rule={rule}
              profile={profile}
              frame={frame}
              winner={winner}
              snapshots={snapshots}
              snapId={snap.id}
              onSnap={setSnapId}
              items={items}
              focus={focus}
              setFocus={setFocus}
              setItems={setItems}
              tool={tool}
              setTool={setTool}
              update={(f) => updateRule(rule.id, f)}
              remove={() => {
                setProfile((p) => ({ ...p, rules: p.rules.filter((r) => r.id !== rule.id) }));
                select({ kind: "rule", id: profile.rules.find((r) => r.id !== rule.id)?.id ?? "" });
              }}
            />
          )}
          {screen && (
            <ScreenEditor
              screenId={screen.id}
              profile={profile}
              frame={frame}
              snapshots={snapshots}
              snapId={snap.id}
              onSnap={setSnapId}
              items={items}
              focus={focus}
              setFocus={setFocus}
              setItems={setItems}
              tool={tool}
              setTool={setTool}
              setProfile={setProfile}
              onRemoved={() => select({ kind: "rule", id: profile.rules[0]?.id ?? "" })}
            />
          )}
          {!rule && !screen && <div className="empty">Pick a rule or screen on the left, or add one.</div>}
        </div>
      </div>

      {showJson && <JsonDialog profile={profile} onClose={() => setShowJson(false)} onApply={setProfile} />}
      {conflict && (
        <div className="rules-conflict" role="alert">
          <span>These rules were changed outside the Rules tab (for example by an AI client) while you were editing.</span>
          <button onClick={keepTheirs}>Use the new rules</button>
          <button onClick={keepMine}>Keep my edits</button>
        </div>
      )}
      <div className="mock-note">
        {save.error
          ? `Not saved: ${save.error}`
          : save.skipped.length
            ? `Saved · the bot skips ${save.skipped.length} unfinished: ${save.skipped.join("; ")}`
            : outside
              ? "Updated from outside the Rules tab · Run uses these rules"
              : "Saved automatically · Run uses these rules"}
        {isMock && " · browser preview"}
      </div>
    </section>
    </SizeCtx.Provider>
  );
}

/* ---------- left column: rules + screens ---------- */

function RuleList(props: {
  profile: RuleProfile;
  frame: Frame;
  winner: string | null;
  sel: Sel;
  onSelect: (s: Sel) => void;
  setProfile: (f: (p: RuleProfile) => RuleProfile) => void;
}) {
  const { profile, frame, winner, sel, onSelect, setProfile } = props;
  const move = (i: number, d: number) =>
    setProfile((p) => {
      const rules = [...p.rules];
      const j = i + d;
      if (j < 0 || j >= rules.length) return p;
      [rules[i], rules[j]] = [rules[j], rules[i]];
      return { ...p, rules };
    });
  return (
    <aside className="side-col">
      <div className="section-head">
        <span className="eyebrow">Rules <span className="count">top wins</span></span>
        <button
          className="chip-btn"
          onClick={() => {
            const r = newRule(profile);
            setProfile((p) => ({ ...p, rules: [r, ...p.rules] }));
            onSelect({ kind: "rule", id: r.id });
          }}
        >
          + Rule
        </button>
      </div>
      <ol className="rule-list">
        {profile.rules.map((r, i) => {
          const res = evaluateRule(frame, r, profile);
          const state = !r.enabled ? "off" : r.id === winner ? "win" : res.status === "match" ? "match" : "idle";
          const scr = profile.screens.find((s) => s.id === r.screen);
          return (
            <li key={r.id} className={"rule-row " + state + (sel.kind === "rule" && sel.id === r.id ? " selected" : "")}>
              <button className="rule-main" onClick={() => onSelect({ kind: "rule", id: r.id })}>
                <span className="idx">{i + 1}</span>
                <span className={"state-dot " + state} title={state === "win" ? "Would click now" : explainRule(frame, r, profile)} />
                <span className="rule-text">
                  <span className="rule-name">{r.name}</span>
                  <span className="rule-sub">
                    {scr ? scr.name : "Any screen"}
                    {r.cooldownMs > 0 && ` · every ${fmtMs(r.cooldownMs)}`}
                    {state === "win" && <b className="win-tag"> · clicks now</b>}
                  </span>
                </span>
              </button>
              <span className="row-tools">
                <button className="icon-btn" title="Move up" disabled={i === 0} onClick={() => move(i, -1)}>↑</button>
                <button className="icon-btn" title="Move down" disabled={i === profile.rules.length - 1} onClick={() => move(i, 1)}>↓</button>
                <Switch
                  on={r.enabled}
                  onChange={(on) => setProfile((p) => ({ ...p, rules: p.rules.map((x) => (x.id === r.id ? { ...x, enabled: on } : x)) }))}
                />
              </span>
            </li>
          );
        })}
      </ol>

      <div className="section-head screens-head">
        <span className="eyebrow">Screens</span>
        <button
          className="chip-btn"
          onClick={() => {
            const id = uid("screen", profile.screens.map((s) => s.id));
            setProfile((p) => ({ ...p, screens: [...p.screens, { id, name: "New screen", check: { all: [] } }] }));
            onSelect({ kind: "screen", id });
          }}
        >
          + Screen
        </button>
      </div>
      <ul className="screen-list">
        {profile.screens.map((s) => {
          const on = checkItems(s.check).length > 0 && evaluate(frame, s.check, profile).passed;
          return (
            <li key={s.id}>
              <button
                className={"screen-row" + (sel.kind === "screen" && sel.id === s.id ? " selected" : "")}
                onClick={() => onSelect({ kind: "screen", id: s.id })}
              >
                <span className={"state-dot " + (on ? "match" : "idle")} />
                <span className="rule-name">{s.name}</span>
                <span className="rule-sub">{on ? "showing" : "not showing"}</span>
              </button>
            </li>
          );
        })}
      </ul>
    </aside>
  );
}

/* ---------- middle column: snapshots + canvas ---------- */

function SnapshotStrip(props: {
  snapshots: Snapshot[];
  profile: RuleProfile;
  current: string;
  onPick: (id: string) => void;
  sel: Sel;
  capturing: boolean;
  onCapture: () => void;
  onDelete: (id: string) => void;
}) {
  const del = useArm();
  return (
    <div className="snap-strip">
      {props.snapshots.map((s) => {
        const pick = enginePick(s.frame, props.profile);
        const name = props.profile.rules.find((r) => r.id === pick)?.name;
        return (
          <div key={s.id} className="snap-cell">
            <button
              className={"snap" + (s.id === props.current ? " active" : "")}
              title={`${s.name} · ${s.width}×${s.height} pt · ${s.frame.width}×${s.frame.height} px`}
              onClick={() => props.onPick(s.id)}
            >
              <img src={s.url} alt="" />
              <span className="snap-name">{s.name}</span>
              <span className={"snap-pick" + (pick ? " hit" : "")}>{name ? `→ ${name}` : "→ wait"}</span>
            </button>
            {s.captured && (
              <button
                className={"snap-del" + (del.armed === s.id ? " armed" : "")}
                title={del.armed === s.id ? "Click again to delete" : "Delete this snapshot"}
                onClick={(e) => {
                  e.stopPropagation();
                  del.press(s.id, () => props.onDelete(s.id));
                }}
              >
                {del.armed === s.id ? "Delete?" : "×"}
              </button>
            )}
          </div>
        );
      })}
      <button
        className="snap snap-add"
        disabled={props.capturing}
        title="Screenshot the game window (works even when it is covered)"
        onClick={props.onCapture}
      >
        <span>＋</span>
        <span className="snap-name">{props.capturing ? "Capturing…" : "Capture"}</span>
        <span className="snap-pick">game window</span>
      </button>
    </div>
  );
}

function Stage(props: {
  snap: Snapshot;
  items: Check[];
  focus: number | null;
  tool: Tool;
  setTool: (t: Tool) => void;
  rule?: Rule;
  ruleResult?: RuleResult;
  profile: RuleProfile;
  onFocus: (i: number) => void;
  onAdd: (c: Check) => void;
  onRecolor: (rgb: RGB) => void;
  onReshape: (rect: Rect) => void;
  onTarget: (pt: Pt) => void;
}) {
  const { snap, items, focus, tool, setTool, rule, ruleResult, profile } = props;
  const geo = useGeo();
  const stage = useRef<HTMLDivElement>(null);
  const mask = useRef<HTMLCanvasElement>(null);
  const loupe = useRef<HTMLCanvasElement>(null);
  const img = useRef<HTMLImageElement>(null);
  const [cropError, setCropError] = useState("");
  const [hover, setHover] = useState<{ x: number; y: number; rgb: RGB } | null>(null);
  const [drag, setDrag] = useState<{ a: { x: number; y: number }; b: { x: number; y: number } } | null>(null);
  // Moving or resizing the focused region on the snapshot (window points).
  const [shape, setShape] = useState<{ handle: Handle; a: { x: number; y: number }; from: Rect; now: Rect } | null>(null);

  const toPx = (e: ReactPointerEvent) => {
    const r = stage.current!.getBoundingClientRect();
    const x = Math.min(geo.w - 1, Math.max(0, Math.floor(((e.clientX - r.left) / r.width) * geo.w)));
    const y = Math.min(geo.h - 1, Math.max(0, Math.floor(((e.clientY - r.top) / r.height) * geo.h)));
    return { x, y };
  };

  // Paint every pixel the focused check would accept, so a loose tolerance
  // that also matches other parts of the screen is visible at once.
  const focused = focus !== null ? items[focus] : undefined;
  // The mask is drawn at the frame's own resolution (Retina captures too).
  const FW = snap.frame.width, FH = snap.frame.height;
  useEffect(() => {
    const c = mask.current;
    if (!c) return;
    const ctx = c.getContext("2d")!;
    ctx.clearRect(0, 0, FW, FH);
    const inner = focused && "not" in focused ? focused.not : focused;
    if (!inner || !("pixel" in inner || "region" in inner)) return;
    const spec = "pixel" in inner ? inner.pixel : inner.region;
    const out = ctx.createImageData(FW, FH);
    const d = snap.frame.data;
    let x0 = 0, y0 = 0, x1 = FW, y1 = FH;
    if ("region" in inner) {
      const r = inner.region.rect;
      x0 = Math.floor(r.x * FW); y0 = Math.floor(r.y * FH);
      x1 = Math.min(FW, Math.ceil((r.x + r.width) * FW)); y1 = Math.min(FH, Math.ceil((r.y + r.height) * FH));
    }
    for (let y = y0; y < y1; y++) {
      for (let x = x0; x < x1; x++) {
        const i = (y * FW + x) * 4;
        const diff = Math.max(Math.abs(d[i] - spec.rgb[0]), Math.abs(d[i + 1] - spec.rgb[1]), Math.abs(d[i + 2] - spec.rgb[2]));
        if (diff <= spec.tolerance) {
          out.data[i] = 255; out.data[i + 1] = 0; out.data[i + 2] = 200; out.data[i + 3] = 170;
        }
      }
    }
    ctx.putImageData(out, 0, 0);
  }, [focused, snap]);

  useEffect(() => {
    const c = loupe.current;
    if (!c || !img.current) return;
    const ctx = c.getContext("2d")!;
    ctx.imageSmoothingEnabled = false;
    ctx.clearRect(0, 0, c.width, c.height);
    if (!hover) return;
    // Hover is in points; the image may be larger (Retina), so scale the source.
    const sx = img.current.naturalWidth / geo.w, sy = img.current.naturalHeight / geo.h;
    ctx.drawImage(img.current, (hover.x - 5) * sx, (hover.y - 5) * sy, 11 * sx, 11 * sy, 0, 0, 88, 88);
    ctx.strokeStyle = "#fff";
    ctx.lineWidth = 1.5;
    ctx.strokeRect(40, 40, 8, 8);
  }, [hover]);

  const onMove = (e: ReactPointerEvent) => {
    const p = toPx(e);
    const rgb = colorAt(snap.frame, geo.snapPoint(p.x, p.y));
    if (rgb) setHover({ ...p, rgb });
    if (drag) setDrag({ ...drag, b: p });
    if (shape) setShape({ ...shape, now: reshapeRect(shape.from, shape.handle, p.x - shape.a.x, p.y - shape.a.y, geo.w, geo.h) });
  };
  const onDown = (e: ReactPointerEvent) => {
    const p = toPx(e);
    const handle = (e.target as Element).getAttribute?.("data-handle") as Handle | null;
    const inner = focused && "not" in focused ? focused.not : focused;
    if (!tool && handle && inner && "region" in inner) {
      // Capture on the stage so the whole drag (and its release) lands here.
      stage.current!.setPointerCapture?.(e.pointerId);
      const r = inner.region.rect;
      const from = { x: Math.round(r.x * geo.w), y: Math.round(r.y * geo.h), width: Math.round(r.width * geo.w), height: Math.round(r.height * geo.h) };
      setShape({ handle, a: p, from, now: from });
      return;
    }
    if (tool === "template" || tool === "region" || tool === "area") {
      (e.target as Element).setPointerCapture?.(e.pointerId);
      setDrag({ a: p, b: p });
    }
  };
  const toRect = (r: Rect): Rect => ({ x: round4(r.x / geo.w), y: round4(r.y / geo.h), width: round4(r.width / geo.w), height: round4(r.height / geo.h) });
  // Use the same inclusive capture bounds for the live size and the saved
  // pixels, even on Retina displays and when dragging backwards.
  const cropBounds = (a: Pt, b: Pt) => {
    const x = Math.floor(Math.min(a.x, b.x) * FW / geo.w);
    const y = Math.floor(Math.min(a.y, b.y) * FH / geo.h);
    const width = Math.ceil((Math.max(a.x, b.x) + 1) * FW / geo.w) - x;
    const height = Math.ceil((Math.max(a.y, b.y) + 1) * FH / geo.h) - y;
    const valid = [width, height].every(n => n >= 4 && n <= MAX_TEMPLATE_SIDE);
    const label = `${width} × ${height} px · ${valid ? "Release to add image" : "Use 4–" + MAX_TEMPLATE_SIDE + " px per side"}`;
    return { x, y, width, height, valid, label };
  };
  const crop = tool === "template" && drag ? cropBounds(drag.a, drag.b) : null;
  useEffect(() => {
    setCropError("");
    setDrag(null);
  }, [tool, snap.id]);
  const onUp = (e: ReactPointerEvent) => {
    const p = toPx(e);
    const pt = geo.snapPoint(p.x, p.y);
    if (shape) {
      const moved = shape.now.x !== shape.from.x || shape.now.y !== shape.from.y || shape.now.width !== shape.from.width || shape.now.height !== shape.from.height;
      if (moved) props.onReshape(toRect(shape.now));
      setShape(null);
      return;
    }
    if (tool === "template" && drag) {
      setDrag(null);
      const { x, y, width, height, valid, label } = cropBounds(drag.a, p);
      if (!valid) {
        setCropError(label);
        return;
      }
      const rgb: number[] = [];
      for (let row = y; row < y+height; row++) {
        for (let col = x; col < x+width; col++) {
          const i = (row*FW+col)*4;
          const d = snap.frame.data;
          rgb.push(d[i], d[i+1], d[i+2]);
        }
      }
      props.onAdd({ template: { width, height, rgb, tolerance: 12 } });
      setCropError("");
      setTool(null);
      return;
    }
    if (tool === "area" && drag) {
      const x = Math.min(drag.a.x, p.x), y = Math.min(drag.a.y, p.y);
      const w = Math.abs(p.x - drag.a.x) + 1, h = Math.abs(p.y - drag.a.y) + 1;
      setDrag(null);
      if (w < 4 || h < 4) return;
      props.onReshape(toRect({ x, y, width: w, height: h }));
      return;
    }
    if (tool === "pick") {
      const rgb = colorAt(snap.frame, pt)!;
      props.onAdd({ pixel: { point: pt, rgb, tolerance: DEFAULT_TOLERANCE } });
    } else if (tool === "color") {
      props.onRecolor(colorAt(snap.frame, pt)!);
    } else if (tool === "target") {
      props.onTarget(pt);
      setTool(null);
    } else if (tool === "region" && drag) {
      const x = Math.min(drag.a.x, p.x), y = Math.min(drag.a.y, p.y);
      const w = Math.abs(p.x - drag.a.x) + 1, h = Math.abs(p.y - drag.a.y) + 1;
      setDrag(null);
      if (w < 4 || h < 4) return;
      const rgb = colorAt(snap.frame, geo.snapPoint(drag.a.x, drag.a.y))!;
      props.onAdd({
        region: {
          rect: { x: round4(x / geo.w), y: round4(y / geo.h), width: round4(w / geo.w), height: round4(h / geo.h) },
          rgb,
          tolerance: DEFAULT_TOLERANCE,
          minPixels: 20,
        },
      });
      setTool(null);
    }
  };

  const target = ruleResult?.target ?? (rule && "fixed" in rule.do.click.target ? rule.do.click.target.fixed : undefined);
  const targetLive = ruleResult?.status === "match";

  return (
    <div className="stage-wrap">
      <div className="toolbar">
        <ToolButton tool="pick" cur={tool} set={setTool} label="Pick colour" hint="Click pixels to add colour checks" />
        <ToolButton tool="region" cur={tool} set={setTool} label="Region" hint="Draw the area to search. Its colour starts as the pixel you press on; change it on the check." />
        <ToolButton tool="template" cur={tool} set={setTool} label="Match image" hint="Drag around an icon to find it anywhere in the window" />
        {rule && <ToolButton tool="target" cur={tool} set={setTool} label="Click target" hint="Click where the bot should click" />}
        <span className="hover-read">
          {hover ? (
            <>
              <span className="swatch" style={{ width: 12, height: 12, background: hex(hover.rgb) }} />
              <span><em>X</em>{hover.x}</span>
              <span><em>Y</em>{hover.y}</span>
              <span>{hex(hover.rgb)}</span>
            </>
          ) : (
            <span className="faint">{tool ? "Esc to stop" : "Hover the snapshot"}</span>
          )}
        </span>
      </div>
      <div className="stage-row">
        <div
          ref={stage}
          className={"stage" + (tool ? " tool-" + tool : "")}
          // Never wider than the game window itself: a capture shown at its
          // own point size stays sharp instead of being stretched.
          style={{ aspectRatio: `${geo.w} / ${geo.h}`, width: `min(100%, ${geo.w}px)` }}
          onPointerMove={onMove}
          onPointerLeave={() => setHover(null)}
          onPointerDown={onDown}
          onPointerCancel={() => { setDrag(null); setShape(null); }}
          onPointerUp={onUp}
        >
          <img ref={img} src={snap.url} alt={snap.name} draggable={false} />
          {tool === "color" && focus !== null && (
            <div className="tool-banner" role="status">
              🎨 Click the snapshot to set the colour check {focus + 1} searches for. Esc to cancel.
            </div>
          )}
          {tool === "area" && focus !== null && (
            <div className="tool-banner" role="status">
              ⬚ Drag a new area for check {focus + 1}. Its colour stays the same. Esc to cancel.
            </div>
          )}
          {tool === "template" && (
            <div className="tool-banner" role="status" data-size={crop ? (crop.valid ? "valid" : "invalid") : cropError ? "invalid" : undefined}>
              {crop?.label ?? (cropError || `Drag around an icon or button · 4–${MAX_TEMPLATE_SIDE} px per side`)}
            </div>
          )}
          {tool === "region" && (
            <div className="tool-banner" role="status">
              Press on the colour to search for, then drag the area. You can change the colour on the check afterwards.
            </div>
          )}
          <canvas ref={mask} width={FW} height={FH} className="mask" />
          <svg viewBox={`0 0 ${geo.w} ${geo.h}`} className="overlay">
            {items.map((c, i) => (
              <Marker
                key={i}
                check={c}
                i={i}
                focused={focus === i}
                outcome={evaluate(snap.frame, c, profile)}
                onFocus={() => props.onFocus(i)}
                toolActive={!!tool}
                live={focus === i && shape ? shape.now : undefined}
              />
            ))}
            {items.map((check, i) => {
              if (!("template" in check)) return null;
              const found = evaluate(snap.frame, check, profile).found;
              const w = check.template.width * geo.w / FW, h = check.template.height * geo.h / FH;
              return found && <rect key={i} x={found.x*geo.w-w/2} y={found.y*geo.h-h/2} width={w} height={h} rx="3" fill="none" stroke="#42e6aa" strokeWidth="2" pointerEvents="none" />;
            })}
            {ruleResult?.found && (
              <path
                d={`M${ruleResult.found.x * geo.w} ${ruleResult.found.y * geo.h - 7}l7 7l-7 7l-7 -7z`}
                className="found-mark"
              />
            )}
            {target && (
              <g className={"target" + (targetLive ? " live" : "")} transform={`translate(${target.x * geo.w} ${target.y * geo.h})`}>
                <circle r="11" />
                <path d="M-18 0h9M9 0h9M0 -18v9M0 9v9" />
                <text y="32" textAnchor="middle">{targetLive ? "clicks here" : "click target"}</text>
              </g>
            )}
            {drag && (
              <rect
                className="drag-rect"
                x={Math.min(drag.a.x, drag.b.x)}
                y={Math.min(drag.a.y, drag.b.y)}
                width={Math.abs(drag.b.x - drag.a.x) + 1}
                height={Math.abs(drag.b.y - drag.a.y) + 1}
              />
            )}
          </svg>
        </div>
        <div className="loupe-col">
          <canvas ref={loupe} width={88} height={88} className="loupe" />
          <span className="faint small">Zoom 8×</span>
          {focused && !("template" in focused) && <span className="mask-key"><span className="swatch" /> pixels this check accepts</span>}
        </div>
      </div>
    </div>
  );
}

function Crop({ template }: { template: Template }) {
  const ref = useRef<HTMLCanvasElement>(null);
  const { width, height, rgb } = template;
  useEffect(() => {
    const ctx = ref.current?.getContext("2d");
    if (!ctx) return;
    const pixels = ctx.createImageData(width, height);
    for (let i = 0; i < width*height; i++) {
      for (let c = 0; c < 3; c++) pixels.data[i*4+c] = rgb[i*3+c];
      pixels.data[i*4+3] = 255;
    }
    ctx.putImageData(pixels, 0, 0);
  }, [width, height, rgb]);
  if (!(width > 0 && width <= MAX_TEMPLATE_SIDE && height > 0 && height <= MAX_TEMPLATE_SIDE)) return null;
  return <canvas className="crop" ref={ref} width={width} height={height} />;
}

function ToolButton({ tool, cur, set, label, hint }: { tool: Tool; cur: Tool; set: (t: Tool) => void; label: string; hint: string }) {
  return (
    <button className={"tool" + (cur === tool ? " on" : "")} title={hint} onClick={() => set(cur === tool ? null : tool)}>
      {tool === "pick" && <PipetteIcon />}
      {tool === "region" && <RegionIcon />}
      {tool === "template" && <ImageIcon />}
      {tool === "target" && <TargetIcon />}
      {label}
    </button>
  );
}

function Marker({ check, i, focused, outcome, onFocus, toolActive, live }: { check: Check; i: number; focused: boolean; outcome: Outcome; onFocus: () => void; toolActive: boolean; live?: Rect }) {
  const inverted = "not" in check;
  const inner = inverted ? check.not : check;
  const cls = "marker" + (focused ? " focused" : "") + (outcome.passed ? " pass" : " fail");
  const style = toolActive ? { pointerEvents: "none" as const } : undefined;
  const geo = useGeo();
  if ("pixel" in inner) {
    const { x, y } = inner.pixel.point;
    return (
      <g className={cls} onPointerUp={(e) => { e.stopPropagation(); onFocus(); }} style={style} transform={`translate(${x * geo.w} ${y * geo.h})`}>
        <circle r={focused ? 12 : 10} className="ring" />
        <circle r={focused ? 8 : 6.5} fill={hex(inner.pixel.rgb)} className="fill" />
        <text x="13" y="-10" className="pin-label">{inverted ? `${i + 1} not` : i + 1}</text>
      </g>
    );
  }
  if ("region" in inner) {
    const n = inner.region.rect;
    // Window points; while dragging, the live shape.
    const r = live ?? { x: n.x * geo.w, y: n.y * geo.h, width: n.width * geo.w, height: n.height * geo.h };
    const edit = focused && !toolActive;
    const corners: [Handle, number, number][] = [
      ["nw", r.x, r.y], ["ne", r.x + r.width, r.y], ["sw", r.x, r.y + r.height], ["se", r.x + r.width, r.y + r.height],
    ];
    return (
      <g className={cls + (edit ? " editable" : "")} onPointerUp={onFocus} style={style}>
        <rect x={r.x} y={r.y} width={r.width} height={r.height} className="region-rect" data-handle={edit ? "move" : undefined}>
          {edit && <title>Drag to move. Drag a corner to resize.</title>}
        </rect>
        <text x={r.x + 6} y={r.y + 16} className="pin-label">{i + 1} region</text>
        {edit && corners.map(([h, x, y]) => (
          <rect key={h} x={x - 6} y={y - 6} width={12} height={12} className={"handle " + h} data-handle={h} data-testid={`handle-${h}`} />
        ))}
      </g>
    );
  }
  return null;
}

/* ---------- right column: editors ---------- */

interface CheckListProps {
  items: Check[];
  profile: RuleProfile;
  frame: Frame;
  focus: number | null;
  setFocus: (i: number | null) => void;
  setItems: (c: Check[]) => void;
  tool: Tool;
  setTool: (t: Tool) => void;
  exclude?: string;
  /** The check "Click where found" clicks, marked on its card. */
  clicked?: number | null;
}

function CheckList({ items, profile, frame, focus, setFocus, setItems, tool, setTool, exclude, clicked }: CheckListProps) {
  const replace = (i: number, c: Check) => setItems(items.map((x, j) => (j === i ? c : x)));
  const screens = profile.screens.filter((s) => s.id !== exclude);
  return (
    <div className="check-list">
      {items.length === 0 && (
        <div className="hint-box">
          Use <b>Pick colour</b> and click the snapshot to add the first check.
        </div>
      )}
      {items.map((c, i) => (
        <CheckRow
          key={i}
          i={i}
          check={c}
          outcome={evaluate(frame, c, profile)}
          inner={"not" in c ? evaluate(frame, c.not, profile) : undefined}
          focused={focus === i}
          clicks={clicked === i}
          onFocus={() => setFocus(focus === i ? null : i)}
          onChange={(n) => replace(i, n)}
          onRemove={() => {
            setItems(items.filter((_, j) => j !== i));
            setFocus(null);
          }}
          screens={screens}
          frame={frame}
          profile={profile}
          picking={tool === "color" && focus === i}
          onPickColor={() => {
            const on = tool === "color" && focus === i;
            setFocus(i);
            setTool(on ? null : "color");
          }}
          redrawing={tool === "area" && focus === i}
          onRedraw={() => {
            const on = tool === "area" && focus === i;
            setFocus(i);
            setTool(on ? null : "area");
          }}
        />
      ))}
      <div className="add-row">
        <button className={"chip-btn" + (tool === "pick" ? " on" : "")} onClick={() => setTool(tool === "pick" ? null : "pick")}>+ Pixel</button>
        <button className={"chip-btn" + (tool === "region" ? " on" : "")} onClick={() => setTool(tool === "region" ? null : "region")}>+ Region</button>
        <button className={"chip-btn" + (tool === "template" ? " on" : "")} onClick={() => setTool(tool === "template" ? null : "template")}>+ Image</button>
        {screens.length > 0 && (
          <button className="chip-btn" onClick={() => setItems([...items, { screen: { id: screens[0].id } }])}>+ Screen</button>
        )}
      </div>
    </div>
  );
}

function CheckRow(props: {
  i: number;
  check: Check;
  outcome: Outcome;
  inner?: Outcome;
  focused: boolean;
  clicks?: boolean;
  onFocus: () => void;
  onChange: (c: Check) => void;
  onRemove: () => void;
  screens: { id: string; name: string }[];
  frame: Frame;
  profile: RuleProfile;
  picking: boolean;
  onPickColor: () => void;
  redrawing: boolean;
  onRedraw: () => void;
}) {
  const { i, check, outcome, focused, onFocus, onChange, onRemove, screens } = props;
  const why = explainCheck(props.frame, check, props.profile);
  const fix = toleranceFix(props.frame, check);
  const geo = useGeo();
  const inverted = "not" in check;
  const base = inverted ? check.not : check;
  const detail = props.inner ?? outcome;
  const wrap = (c: Check): Check => (inverted ? { not: c } : c);
  const pass = (
    <>
      {props.clicks && <span className="clicks-tag" title="Do clicks where this condition is found">clicks here</span>}
      <span className={"verdict " + (outcome.passed ? "pass" : "fail")}>{outcome.passed ? "✓" : "✗"}</span>
    </>
  );

  let body;
  if ("pixel" in base) {
    const p = geo.px(base.pixel.point);
    body = (
      <>
        <div className="check-top">
          <ColorSwatch i={i} rgb={base.pixel.rgb} picking={props.picking} onPick={props.onPickColor} />
          <span className="check-title">
            <b>{i + 1}</b> {inverted ? "Pixel is NOT" : "Pixel"} at ({p.x}, {p.y})
            <span className="check-sub">
              want {hex(base.pixel.rgb)} · got
              <span className="swatch" style={{ width: 10, height: 10, background: detail.actual ? hex(detail.actual) : undefined }} />
              {detail.actual ? hex(detail.actual) : "—"} · diff {detail.diff ?? "—"}
            </span>
          </span>
          {pass}
        </div>
        <ColorField i={i} rgb={base.pixel.rgb} picking={props.picking} onPick={props.onPickColor} onChange={(rgb) => onChange(withColor(check, rgb))} />
        <Tolerance
          value={base.pixel.tolerance}
          diff={detail.diff}
          onChange={(t) => onChange(wrap({ pixel: { ...base.pixel, tolerance: t } }))}
        />
      </>
    );
  } else if ("template" in base) {
    const t = base.template;
    body = <>
      <div className="check-top">
        <Crop template={t} />
        <span className="check-title"><b>{i+1}</b> {inverted ? "Exclude image" : "Image"}
          <span className="check-sub">{t.width} × {t.height} px</span>
        </span>
        {pass}
      </div>
      <Tolerance value={t.tolerance} onChange={(tolerance) => onChange(wrap({ template: { ...t, tolerance } }))} />
      <div className="check-sub">First match · original size</div>
    </>;
  } else if ("region" in base) {
    const r = base.region.rect;
    body = (
      <>
        <div className="check-top">
          <ColorSwatch i={i} rgb={base.region.rgb} picking={props.picking} onPick={props.onPickColor} />
          <span className="check-title">
            <b>{i + 1}</b> {inverted ? "Region has NO" : "Region has"} {hex(base.region.rgb)}
            <span className="check-sub">
              area {Math.round(r.width * geo.w)}×{Math.round(r.height * geo.h)} at ({Math.floor(r.x * geo.w)}, {Math.floor(r.y * geo.h)}) ·
              found {detail.count ?? 0} px, need {base.region.minPixels}
            </span>
          </span>
          {pass}
        </div>
        <ColorField i={i} rgb={base.region.rgb} picking={props.picking} onPick={props.onPickColor} onChange={(rgb) => onChange(withColor(check, rgb))} />
        <AreaField i={i} rect={r} onChange={(rect) => onChange(withRect(check, rect))} />
        <Tolerance value={base.region.tolerance} onChange={(t) => onChange(wrap({ region: { ...base.region, tolerance: t } }))} />
        {focused && (
          <>
            <label className="field inline">
              Min pixels
              <input
                type="number"
                min={1}
                value={base.region.minPixels}
                onChange={(e) => onChange(wrap({ region: { ...base.region, minPixels: Math.max(1, Number(e.target.value) || 1) } }))}
              />
            </label>
          </>
        )}
      </>
    );
  } else if ("screen" in base) {
    body = (
      <div className="check-top">
        <span className="swatch big screen-swatch">▣</span>
        <span className="check-title">
          <b>{i + 1}</b> {inverted ? "Screen is NOT" : "Screen is"}
          <select value={base.screen.id} onClick={(e) => e.stopPropagation()} onChange={(e) => onChange(wrap({ screen: { id: e.target.value } }))}>
            {screens.map((s) => <option key={s.id} value={s.id}>{s.name}</option>)}
          </select>
        </span>
        {pass}
      </div>
    );
  } else {
    body = (
      <div className="check-top">
        <span className="check-title">Advanced group check · edit in JSON</span>
        {pass}
      </div>
    );
  }

  return (
    <div className={"check" + (focused ? " focused" : "") + (outcome.passed ? "" : " failing")} onClick={onFocus}>
      {body}
      {why && (
        <div className="why" onClick={(e) => e.stopPropagation()}>
          <span>✗ {why}</span>
          {fix !== null && "pixel" in check && (
            <button className="mini fix" onClick={() => onChange({ pixel: { ...check.pixel, tolerance: fix } })}>
              Allow ±{fix}
            </button>
          )}
        </div>
      )}
      <div className="check-tools" onClick={(e) => e.stopPropagation()}>
        {"region" in base && (
          <button type="button" className={"mini" + (props.redrawing ? " on" : "")} title="Drag a new area on the snapshot; the colour stays" onClick={props.onRedraw}>
            {props.redrawing ? "Drag on the snapshot…" : "Redraw area"}
          </button>
        )}
        <button className={"mini" + (inverted ? " on" : "")} onClick={() => onChange(inverted ? base : { not: base })}>
          {inverted ? "Inverted" : "Invert"}
        </button>
        <button className="mini danger" onClick={onRemove}>Remove</button>
      </div>
    </div>
  );
}

/** The colour a check looks for; click it to pick another from the snapshot. */
function ColorSwatch({ i, rgb, picking, onPick }: { i: number; rgb: RGB; picking: boolean; onPick: () => void }) {
  return (
    <button
      type="button"
      className={"swatch big swatch-btn" + (picking ? " picking" : "")}
      style={{ background: hex(rgb) }}
      title={`Searching for ${hex(rgb)}. Click, then click the snapshot to pick another colour.`}
      aria-label={`Change colour of check ${i + 1}`}
      onClick={(e) => {
        e.stopPropagation();
        onPick();
      }}
    />
  );
}

/** Area row: whole-point X/Y/W/H, kept inside the window. */
function AreaField({ i, rect, onChange }: { i: number; rect: Rect; onChange: (r: Rect) => void }) {
  const geo = useGeo();
  const px = { x: Math.round(rect.x * geo.w), y: Math.round(rect.y * geo.h), width: Math.round(rect.width * geo.w), height: Math.round(rect.height * geo.h) };
  const set = (k: keyof Rect, v: number) => {
    const n = { ...px, [k]: Math.round(v) };
    n.x = Math.min(Math.max(0, n.x), geo.w - 4);
    n.y = Math.min(Math.max(0, n.y), geo.h - 4);
    n.width = Math.min(Math.max(4, n.width), geo.w - n.x);
    n.height = Math.min(Math.max(4, n.height), geo.h - n.y);
    onChange({ x: round4(n.x / geo.w), y: round4(n.y / geo.h), width: round4(n.width / geo.w), height: round4(n.height / geo.h) });
  };
  const box = (k: keyof Rect, label: string) => (
    <label className="area-num">
      <em>{label}</em>
      <input
        type="number"
        aria-label={`${label} of check ${i + 1}`}
        value={px[k]}
        onChange={(e) => e.target.value !== "" && set(k, Number(e.target.value))}
      />
    </label>
  );
  return (
    <div className="color-field area-field" onClick={(e) => e.stopPropagation()}>
      <span>Area</span>
      {box("x", "X")}
      {box("y", "Y")}
      {box("width", "W")}
      {box("height", "H")}
    </div>
  );
}

/** Colour row: pick from the snapshot or type a hex value. */
function ColorField({ i, rgb, picking, onPick, onChange }: { i: number; rgb: RGB; picking: boolean; onPick: () => void; onChange: (rgb: RGB) => void }) {
  const value = hex(rgb);
  const [text, setText] = useState(value);
  // Keyed on the hex string, not the array: a re-render with an equal colour
  // (a new array from a reload or save) must not wipe what is being typed.
  useEffect(() => setText(value), [value]);
  const bad = parseHex(text) === null;
  return (
    <div className="color-field" onClick={(e) => e.stopPropagation()}>
      <span>Colour</span>
      <button type="button" className={"mini" + (picking ? " on" : "")} onClick={onPick}>
        <PipetteIcon /> {picking ? "Click the snapshot…" : "Pick from snapshot"}
      </button>
      <input
        className={"mono hex-input" + (bad ? " bad" : "")}
        aria-label={`Hex colour of check ${i + 1}`}
        value={text}
        spellCheck={false}
        onChange={(e) => {
          setText(e.target.value);
          const next = parseHex(e.target.value);
          if (next) onChange(next);
        }}
        onBlur={() => setText(value)}
      />
    </div>
  );
}

function Tolerance({ value, diff, onChange }: { value: number; diff?: number; onChange: (v: number) => void }) {
  return (
    <label className="tolerance" onClick={(e) => e.stopPropagation()}>
      <span>Tolerance</span>
      <input type="range" min={0} max={60} value={value} onChange={(e) => onChange(Number(e.target.value))} />
      <span className="mono">±{value}</span>
      {diff !== undefined && <span className={"mono " + (diff <= value ? "ok" : "bad")}>{diff <= value ? "fits" : "too far"}</span>}
    </label>
  );
}

function RuleEditor(props: {
  rule: Rule;
  profile: RuleProfile;
  frame: Frame;
  winner: string | null;
  snapshots: Snapshot[];
  snapId: string;
  onSnap: (id: string) => void;
  items: Check[];
  focus: number | null;
  setFocus: (i: number | null) => void;
  setItems: (c: Check[]) => void;
  tool: Tool;
  setTool: (t: Tool) => void;
  update: (f: (r: Rule) => Rule) => void;
  remove: () => void;
}) {
  const { rule, profile, frame, winner, update } = props;
  const geo = useGeo();
  const res = evaluateRule(frame, rule, profile);
  const choices = clickChoices(props.items);
  const clicked = clickIndex(rule);
  const t = rule.do.click.target;
  const winnerName = profile.rules.find((r) => r.id === winner)?.name;
  const then = rule.then;
  const thenKind = then === "nothing" ? "nothing" : "wait" in then ? "wait" : "waitUntil";
  const setThen = (a: After) => update((r) => ({ ...r, then: a }));

  return (
    <div className="editor">
      <div className="editor-head">
        <input className="name-input" value={rule.name} onChange={(e) => update((r) => ({ ...r, name: e.target.value }))} />
        <Switch on={rule.enabled} onChange={(on) => update((r) => ({ ...r, enabled: on }))} />
      </div>

      <div className={"result " + (rule.id === winner ? "win" : res.status === "match" ? "match" : "miss")}>
        {rule.id === winner
          ? `✓ Matches this snapshot. The bot would click (${geo.px(res.target!).x}, ${geo.px(res.target!).y}).`
          : res.status === "match"
            ? `✓ Matches, but “${winnerName}” is higher in the list and wins.`
            : `✗ Does not fire on this snapshot: ${explainRule(frame, rule, profile)}.`}
      </div>

      <label className="field">
        <span className="eyebrow">Only on screen</span>
        <select value={rule.screen ?? ""} onChange={(e) => update((r) => ({ ...r, screen: e.target.value || null }))}>
          <option value="">Any screen</option>
          {profile.screens.map((s) => <option key={s.id} value={s.id}>{s.name}</option>)}
        </select>
      </label>

      <div className="block">
        <span className="eyebrow">When all of these match</span>
        <CheckList {...props} clicked={clicked} />
      </div>

      <div className="block">
        <span className="eyebrow">Do</span>
        <div className="seg">
          <button className={"fixed" in t ? "on" : ""} onClick={() => update((r) => ({ ...r, do: { click: { target: { fixed: "fixed" in t ? t.fixed : res.found ?? { x: 0.5, y: 0.5 } } } } }))}>
            Click a fixed point
          </button>
          <button
            className={"found" in t ? "on" : ""}
            disabled={choices.length === 0}
            title={choices.length ? "" : "Add a Pixel, Region or Image check first"}
            onClick={() => {
              const first = choices.find((i) => "region" in props.items[i]) ?? choices[0];
              update((r) => clickFrom(r, first));
            }}
          >
            Click where found
          </button>
        </div>
        {"fixed" in t ? (
          <div className="row">
            <span className="mono">Click ({geo.px(t.fixed).x}, {geo.px(t.fixed).y})</span>
            <button className={"chip-btn" + (props.tool === "target" ? " on" : "")} onClick={() => props.setTool(props.tool === "target" ? null : "target")}>
              <TargetIcon /> Set on snapshot
            </button>
          </div>
        ) : (
          <>
          <div className="row">
            <label className="field inline">
              of condition
              <select
                aria-label="Click where this condition is found"
                value={clicked ?? ""}
                onChange={(e) => update((r) => clickFrom(r, Number(e.target.value)))}
              >
                {clicked === null && <option value="">Choose…</option>}
                {choices.map((i) => (
                  <option key={i} value={i}>
                    #{i + 1} {describePositional(props.items[i], geo)}
                  </option>
                ))}
              </select>
            </label>
          </div>
          <div className="row">
            <span className="faint">
              {clicked !== null && "pixel" in props.items[clicked] ? "That pixel, moved by" : "Centre of the match, moved by"}
            </span>
            <label className="field inline">
              offset X
              <input
                type="number"
                value={Math.round(t.found.offset.x * geo.w)}
                onChange={(e) => update((r) => ({ ...r, do: { click: { target: { found: { ...t.found, offset: { x: round4((Number(e.target.value) || 0) / geo.w), y: t.found.offset.y } } } } } }))}
              />
            </label>
            <label className="field inline">
              offset Y
              <input
                type="number"
                value={Math.round(t.found.offset.y * geo.h)}
                onChange={(e) => update((r) => ({ ...r, do: { click: { target: { found: { ...t.found, offset: { x: t.found.offset.x, y: round4((Number(e.target.value) || 0) / geo.h) } } } } } }))}
              />
            </label>
          </div>
          </>
        )}
      </div>

      <div className="block">
        <span className="eyebrow">Then</span>
        <div className="row">
          <select
            value={thenKind}
            onChange={(e) => {
              const k = e.target.value;
              if (k === "nothing") setThen("nothing");
              else if (k === "wait") setThen({ wait: { ms: DEFAULT_WAIT_MS } });
              else setThen({ waitUntil: { check: { screen: { id: profile.screens[0]?.id ?? "" } }, timeoutMs: 3000 } });
            }}
          >
            <option value="nothing">Keep watching</option>
            <option value="wait">Wait</option>
            <option value="waitUntil" disabled={profile.screens.length === 0}>Wait until screen shows</option>
          </select>
          {then !== "nothing" && "wait" in then && (
            <label className="field inline">
              <input type="number" min={0} step={100} value={then.wait.ms} onChange={(e) => setThen({ wait: { ms: Math.max(0, Number(e.target.value) || 0) } })} />
              ms
            </label>
          )}
          {then !== "nothing" && "waitUntil" in then && (
            <>
              <select
                value={"screen" in then.waitUntil.check ? then.waitUntil.check.screen.id : ""}
                onChange={(e) => setThen({ waitUntil: { ...then.waitUntil, check: { screen: { id: e.target.value } } } })}
              >
                {profile.screens.map((s) => <option key={s.id} value={s.id}>{s.name}</option>)}
              </select>
              <label className="field inline">
                max
                <input
                  type="number"
                  min={0}
                  step={500}
                  value={then.waitUntil.timeoutMs}
                  onChange={(e) => setThen({ waitUntil: { ...then.waitUntil, timeoutMs: Math.max(0, Number(e.target.value) || 0) } })}
                />
                ms
              </label>
            </>
          )}
        </div>
      </div>

      <div className="block">
        <span className="eyebrow">Limits</span>
        <label className="field inline">
          Run at most every
          <input
            type="number"
            min={0}
            value={rule.cooldownMs / 1000}
            onChange={(e) => update((r) => ({ ...r, cooldownMs: Math.max(0, Math.round((Number(e.target.value) || 0) * 1000)) }))}
          />
          seconds
        </label>
      </div>

      <TestBench
        snapshots={props.snapshots}
        current={props.snapId}
        onSnap={props.onSnap}
        verdict={(s) => ruleVerdict(s.frame, rule, profile)}
      />

      <div className="editor-foot">
        <button className="mini" onClick={() => navigator.clipboard?.writeText(JSON.stringify(rule, null, 2))}>Copy rule JSON</button>
        <button className="mini danger" onClick={props.remove}>Delete rule</button>
      </div>
    </div>
  );
}

function ScreenEditor(props: {
  screenId: string;
  profile: RuleProfile;
  frame: Frame;
  snapshots: Snapshot[];
  snapId: string;
  onSnap: (id: string) => void;
  items: Check[];
  focus: number | null;
  setFocus: (i: number | null) => void;
  setItems: (c: Check[]) => void;
  tool: Tool;
  setTool: (t: Tool) => void;
  setProfile: (f: (p: RuleProfile) => RuleProfile) => void;
  onRemoved: () => void;
}) {
  const { profile, screenId, setProfile } = props;
  const screen = profile.screens.find((s) => s.id === screenId)!;
  const users = profile.rules.filter((r) => r.screen === screenId);
  const on = props.items.length > 0 && evaluate(props.frame, screen.check, profile).passed;
  return (
    <div className="editor">
      <div className="editor-head">
        <input
          className="name-input"
          value={screen.name}
          onChange={(e) => setProfile((p) => ({ ...p, screens: p.screens.map((s) => (s.id === screenId ? { ...s, name: e.target.value } : s)) }))}
        />
      </div>
      <div className={"result " + (on ? "match" : "miss")}>{on ? "✓ This screen is showing on the snapshot." : "✗ Not showing on this snapshot."}</div>
      <div className="block">
        <span className="eyebrow">Showing when all of these match</span>
        <CheckList {...props} exclude={screenId} />
      </div>
      <TestBench
        snapshots={props.snapshots}
        current={props.snapId}
        onSnap={props.onSnap}
        verdict={(s) => screenVerdict(s.frame, screen, profile)}
      />
      <div className="block">
        <span className="eyebrow">Used by</span>
        <div className="faint">{users.length ? users.map((r) => r.name).join(", ") : "No rules yet"}</div>
      </div>
      <div className="editor-foot">
        <button
          className="mini danger"
          disabled={users.length > 0}
          title={users.length ? "Rules still use this screen" : ""}
          onClick={() => {
            setProfile((p) => ({ ...p, screens: p.screens.filter((s) => s.id !== screenId) }));
            props.onRemoved();
          }}
        >
          Delete screen
        </button>
      </div>
    </div>
  );
}

function TestBench(props: { snapshots: Snapshot[]; current: string; onSnap: (id: string) => void; verdict: (s: Snapshot) => { ok: boolean; text: string } }) {
  return (
    <div className="block">
      <span className="eyebrow">Test on every snapshot</span>
      <ul className="bench">
        {props.snapshots.map((s) => {
          const v = props.verdict(s);
          return (
            <li key={s.id}>
              <button className={"bench-row" + (s.id === props.current ? " active" : "")} onClick={() => props.onSnap(s.id)}>
                <span className={"verdict " + (v.ok ? "pass" : "fail")}>{v.ok ? "✓" : "✗"}</span>
                <span>{s.name}</span>
                <span className="faint">{v.text}</span>
              </button>
            </li>
          );
        })}
      </ul>
    </div>
  );
}

function JsonDialog({ profile, onClose, onApply }: { profile: RuleProfile; onClose: () => void; onApply: (p: RuleProfile) => void }) {
  const [text, setText] = useState(() => JSON.stringify(profile, null, 2));
  const [error, setError] = useState<string | null>(null);
  return (
    <div className="dialog-back" onClick={onClose}>
      <div className="dialog" onClick={(e) => e.stopPropagation()}>
        <div className="section-head">
          <span className="eyebrow">Profile JSON · same format the Rust engine loads</span>
          <button className="icon-btn" onClick={onClose}>✕</button>
        </div>
        <textarea spellCheck={false} value={text} onChange={(e) => setText(e.target.value)} />
        {error && <div className="sample-error">{error}</div>}
        <div className="row end">
          <button className="chip-btn" onClick={() => navigator.clipboard?.writeText(text)}>Copy</button>
          <button
            className="chip-btn on"
            onClick={() => {
              try {
                const p = JSON.parse(text) as RuleProfile;
                if (!Array.isArray(p.rules) || !Array.isArray(p.screens)) throw new Error("Needs rules and screens lists");
                onApply(p);
                onClose();
              } catch (e) {
                setError(String(e));
              }
            }}
          >
            Apply
          </button>
        </div>
      </div>
    </div>
  );
}

function Switch({ on, onChange }: { on: boolean; onChange: (on: boolean) => void }) {
  return (
    <button
      role="switch"
      aria-checked={on}
      className={"switch" + (on ? " on" : "")}
      title={on ? "Enabled" : "Disabled"}
      onClick={(e) => {
        e.stopPropagation();
        onChange(!on);
      }}
    >
      <span />
    </button>
  );
}

function fmtMs(ms: number) {
  return ms >= 60000 ? `${Math.round(ms / 60000)} min` : `${Math.round(ms / 1000)} s`;
}

const svg = { width: 14, height: 14, viewBox: "0 0 24 24", fill: "none", stroke: "currentColor", strokeWidth: 2, strokeLinecap: "round" as const, strokeLinejoin: "round" as const };
const PipetteIcon = () => (<svg {...svg}><path d="m2 22 1-1h3l9-9" /><path d="M3 21v-3l9-9" /><path d="m15 6 3.4-3.4a2.1 2.1 0 1 1 3 3L18 9l.4.4a2.1 2.1 0 1 1-3 3l-3.8-3.8a2.1 2.1 0 1 1 3-3l.4.4Z" /></svg>);
const ImageIcon = () => (<svg {...svg} aria-hidden="true"><rect x="3" y="3" width="18" height="18" rx="3" /><circle cx="9" cy="9" r="2" /><path d="m3 18 5-5 3 3 5-6 5 6" /></svg>);
const RegionIcon = () => (<svg {...svg}><rect x="4" y="4" width="16" height="16" rx="2" strokeDasharray="3 3" /></svg>);
const TargetIcon = () => (<svg {...svg}><circle cx="12" cy="12" r="7" /><path d="M12 2v4M12 18v4M2 12h4M18 12h4" /></svg>);

/** "Region #839B5B" or "Pixel (264, 342)", naming a check in the Do picker. */
function describePositional(c: Check, geo: { px: (p: Pt) => { x: number; y: number } }): string {
  if ("template" in c) return `Image ${c.template.width} × ${c.template.height}`;
  if ("region" in c) return `Region ${hex(c.region.rgb)}`;
  if ("pixel" in c) {
    const p = geo.px(c.pixel.point);
    return `Pixel (${p.x}, ${p.y})`;
  }
  return "";
}
