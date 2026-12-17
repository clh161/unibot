import { useEffect, useState, type ReactNode } from "react";
import { backend, type AiSetup } from "./backend";

/** Things an AI client can do through `unibot mcp`. */
const CAN_DO: { icon: ReactNode; title: string; body: string }[] = [
  { icon: <CameraIcon />, title: "Write rules from a capture", body: "It looks at a snapshot of your window and adds the rules and screens for it." },
  { icon: <DropIcon />, title: "Find the right colours", body: "It samples pixels and finds where a colour appears, so rules hit the exact spot." },
  { icon: <FlaskIcon />, title: "Test rules and explain misses", body: "It runs your rules on saved snapshots and tells you why one did or didn't match." },
  { icon: <EyeIcon />, title: "Check the live window", body: "It can capture the window and do a dry run while the bot runs, without clicking." },
];

/** Example prompts, written so they work for any app. */
const PROMPTS = [
  "Capture my window and write a rule that clicks the Start button whenever it shows up.",
  "Why didn't any of my rules click on the latest snapshot?",
  "Find the exact colour of the green Continue button and use it in my rule.",
  "Test all my rules on every saved snapshot and list the ones that never match.",
  "Add a screen for the loading screen so the bot waits there instead of clicking.",
];

/** The AI tab: what an AI client can do with Unibot, how to connect one, and what to ask. */
export function AiView() {
  const [setup, setSetup] = useState<AiSetup | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [copied, setCopied] = useState<string | null>(null);
  const [armed, setArmed] = useState(false);
  const [busy, setBusy] = useState(false);
  const [client, setClient] = useState<"desktop" | "code" | "other">("desktop");
  useEffect(() => {
    backend.aiSetup().then(setSetup).catch((e) => setError(String(e)));
  }, []);
  useEffect(() => {
    if (!armed) return;
    const t = window.setTimeout(() => setArmed(false), 3000);
    return () => window.clearTimeout(t);
  }, [armed]);
  useEffect(() => {
    if (!copied) return;
    const t = window.setTimeout(() => setCopied(null), 1500);
    return () => window.clearTimeout(t);
  }, [copied]);
  const copy = (what: string, text: string) => {
    navigator.clipboard
      ?.writeText(text)
      .then(() => setCopied(what))
      .catch(() => setError("Cannot copy: select the text and copy it instead."));
  };
  const addToDesktop = async () => {
    setBusy(true);
    setError(null);
    try {
      setSetup(await backend.connectClaudeDesktop());
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
      setArmed(false);
    }
  };

  return (
    <section className="ai">
      <div className="card ai-hero">
        <div className="ai-hero-text">
          <h2>Let AI write and test your rules</h2>
          <p>
            Connect Claude (or another MCP app) and describe what the bot should do in plain words. It reads your
            profiles, looks at captures, edits rules and tests them for you.
          </p>
        </div>
        <div className="ai-safe">
          <ShieldIcon />
          <span>
            <b>AI never clicks.</b> Only Unibot clicks, and only after you press Run. Everything stays on this computer.
          </span>
        </div>
      </div>

      <div className="ai-grid">
        <div className="card ai-can">
          <div className="section-head">
            <span className="eyebrow">What AI can do</span>
          </div>
          <ul className="ai-list">
            {CAN_DO.map((c) => (
              <li key={c.title}>
                <span className="ai-icon">{c.icon}</span>
                <span>
                  <b>{c.title}</b>
                  <span className="ai-body">{c.body}</span>
                </span>
              </li>
            ))}
          </ul>
        </div>

        <div className="card ai-setup">
          <div className="section-head">
            <span className="eyebrow">Connect an app</span>
            {setup?.desktopConnected && <span className="ai-status on">● Claude Desktop connected</span>}
          </div>
          <nav className="tabs ai-clients" aria-label="AI app">
            <button className={client === "desktop" ? "on" : ""} onClick={() => setClient("desktop")}>Claude Desktop</button>
            <button className={client === "code" ? "on" : ""} onClick={() => setClient("code")}>Claude Code</button>
            <button className={client === "other" ? "on" : ""} onClick={() => setClient("other")}>Other apps</button>
          </nav>
          {!setup && !error && <p className="ai-note">Loading…</p>}
          {setup && client === "desktop" && (
            <div className="ai-pane">
              {setup.desktopConnected ? (
                <p className="ai-note ai-done">
                  Added. Restart Claude Desktop if it was open, then ask it about your Unibot rules.
                </p>
              ) : (
                <p className="ai-note">Unibot adds itself to Claude Desktop's settings. Restart Claude Desktop afterwards.</p>
              )}
              <div className="ai-actions">
                <button
                  type="button"
                  className={"btn-small primary-blue" + (armed ? " armed" : "")}
                  disabled={busy || setup.desktopConnected}
                  onClick={() => (armed ? addToDesktop() : setArmed(true))}
                >
                  {setup.desktopConnected ? "Added to Claude Desktop" : armed ? "Click again to change Claude Desktop's settings" : "Add to Claude Desktop"}
                </button>
              </div>
            </div>
          )}
          {setup && client === "code" && (
            <div className="ai-pane">
              <p className="ai-note">Run this once in a terminal:</p>
              <div className="ai-copy">
                <pre className="ai-code">{setup.claudeCode}</pre>
                <button type="button" className="btn-small" onClick={() => copy("code", setup.claudeCode)}>
                  {copied === "code" ? "Copied" : "Copy"}
                </button>
              </div>
            </div>
          )}
          {setup && client === "other" && (
            <div className="ai-pane">
              <p className="ai-note">
                Any app that supports MCP servers: add this entry under <code>mcpServers</code>.
              </p>
              <div className="ai-copy">
                <pre className="ai-code">{setup.desktopEntry}</pre>
                <button type="button" className="btn-small" onClick={() => copy("other", setup.desktopEntry)}>
                  {copied === "other" ? "Copied" : "Copy"}
                </button>
              </div>
            </div>
          )}
          {error && <div className="modal-error">{error}</div>}
        </div>
      </div>

      <div className="card ai-prompts">
        <div className="section-head">
          <span className="eyebrow">Try asking</span>
          <span className="hint">Click to copy, then paste into Claude</span>
        </div>
        <div className="ai-prompt-list">
          {PROMPTS.map((p, i) => (
            <button key={p} type="button" className="ai-prompt" onClick={() => copy(`p${i}`, p)}>
              <span>“{p}”</span>
              <span className="ai-prompt-copy">{copied === `p${i}` ? "Copied" : <CopyIcon />}</span>
            </button>
          ))}
        </div>
      </div>
    </section>
  );
}

const svg = { width: 16, height: 16, viewBox: "0 0 24 24", fill: "none", stroke: "currentColor", strokeWidth: 2, strokeLinecap: "round" as const, strokeLinejoin: "round" as const };
function CameraIcon() { return <svg {...svg}><path d="M4 8h3l2-3h6l2 3h3v11H4z" /><circle cx="12" cy="13" r="3.5" /></svg>; }
function DropIcon() { return <svg {...svg}><path d="M12 3s6 6.5 6 11a6 6 0 0 1-12 0c0-4.5 6-11 6-11Z" /></svg>; }
function FlaskIcon() { return <svg {...svg}><path d="M9 3h6M10 3v6L4.5 19a1.5 1.5 0 0 0 1.3 2h12.4a1.5 1.5 0 0 0 1.3-2L14 9V3" /><path d="M7 15h10" /></svg>; }
function EyeIcon() { return <svg {...svg}><path d="M2 12s3.5-7 10-7 10 7 10 7-3.5 7-10 7S2 12 2 12Z" /><circle cx="12" cy="12" r="3" /></svg>; }
function ShieldIcon() { return <svg {...svg} width={18} height={18}><path d="M12 3 4.5 6v5.5c0 4.6 3.2 8.2 7.5 9.5 4.3-1.3 7.5-4.9 7.5-9.5V6L12 3Z" /><path d="m9 12 2 2 4-4" /></svg>; }
function CopyIcon() { return <svg {...svg} width={13} height={13}><rect x="8" y="8" width="12" height="12" rx="2" /><path d="M16 8V5a1 1 0 0 0-1-1H5a1 1 0 0 0-1 1v10a1 1 0 0 0 1 1h3" /></svg>; }
