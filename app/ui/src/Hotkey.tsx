import { useEffect, useState } from "react";
import { backend, type Hotkey } from "./backend";

const mac = /Mac/i.test(navigator.userAgent);
const MAC_MODS: Record<string, string> = { ctrl: "⌃", control: "⌃", alt: "⌥", option: "⌥", shift: "⇧", super: "⌘", cmd: "⌘", command: "⌘" };
const PC_MODS: Record<string, string> = { ctrl: "Ctrl", control: "Ctrl", alt: "Alt", option: "Alt", shift: "Shift", super: "Win", cmd: "Win", command: "Win" };
const KEYS: Record<string, string> = {
  Space: "Space", Backquote: "`", Backslash: "\\", BracketLeft: "[", BracketRight: "]", Comma: ",", Equal: "=",
  Minus: "-", Period: ".", Quote: "'", Semicolon: ";", Slash: "/", ArrowUp: "↑", ArrowDown: "↓", ArrowLeft: "←", ArrowRight: "→",
};

/** "Alt+Shift+Space" as the keyboard shows it: "⌥⇧Space" on a Mac, "Alt+Shift+Space" on Windows. */
export function formatHotkey(text: string): string {
  if (!text) return "Off";
  const parts = text.split("+").map((p) => p.trim());
  const key = parts.pop() ?? "";
  const mods = parts.map((m) => (mac ? MAC_MODS : PC_MODS)[m.toLowerCase()] ?? m);
  const name = KEYS[key] ?? key.replace(/^Key|^Digit/, "").replace(/^Numpad/, "Num ");
  return mac ? mods.join("") + name : [...mods, name].join("+");
}

/** The shortcut a key press makes, or null while only modifiers are down. */
export function hotkeyFromEvent(e: Pick<KeyboardEvent, "code" | "ctrlKey" | "altKey" | "shiftKey" | "metaKey">): string | null {
  if (!e.code || /^(Control|Alt|Shift|Meta|OS)(Left|Right)?$/.test(e.code) || e.code === "Fn") return null;
  const mods = [e.ctrlKey && "Ctrl", e.altKey && "Alt", e.shiftKey && "Shift", e.metaKey && "Super"].filter(Boolean);
  return [...mods, e.code].join("+");
}

/** Change, reset or turn off the system-wide Run / Pause shortcut. */
export function HotkeyDialog({ onClose, onChange }: { onClose: () => void; onChange: (h: Hotkey) => void }) {
  const [hotkey, setHotkey] = useState<Hotkey | null>(null);
  const [recording, setRecording] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    backend
      .hotkey()
      .then((h) => {
        setHotkey(h);
        setError(h.error);
      })
      .catch((e) => setError(String(e)));
  }, []);
  useEffect(() => {
    const esc = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    window.addEventListener("keydown", esc);
    return () => window.removeEventListener("keydown", esc);
  }, [onClose]);

  const save = async (shortcut: string) => {
    setBusy(true);
    setError(null);
    try {
      const h = await backend.setHotkey(shortcut);
      setHotkey(h);
      onChange(h);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

  // While recording, the old shortcut is off so pressing it here does not run the bot.
  useEffect(() => {
    if (!recording) return;
    backend.holdHotkey(true).catch(() => {});
    const record = (e: KeyboardEvent) => {
      // Ahead of the dialog's own Escape handler: Escape only stops recording.
      e.preventDefault();
      e.stopImmediatePropagation();
      if (e.key === "Escape" && !e.ctrlKey && !e.altKey && !e.metaKey && !e.shiftKey) {
        setRecording(false);
        return;
      }
      const shortcut = hotkeyFromEvent(e);
      if (!shortcut) return;
      setRecording(false);
      save(shortcut);
    };
    window.addEventListener("keydown", record, true);
    return () => {
      window.removeEventListener("keydown", record, true);
      backend.holdHotkey(false).catch(() => {});
    };
    // save only reads setters and onChange, which stay the same while recording.
  }, [recording]);

  const current = hotkey?.shortcut ?? "";
  return (
    <div className="modal-backdrop" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className="modal hotkey-dialog" role="dialog" aria-label="Hotkey">
        <h2>Hotkey</h2>
        <p className="modal-sub">
          Press it in any app, even while the game has the keyboard, to run or pause the bot.
        </p>
        <button
          type="button"
          className={"hotkey-box" + (recording ? " recording" : "") + (current ? "" : " off")}
          aria-label={recording ? "Press the new keys" : "Change hotkey"}
          disabled={!hotkey || busy}
          onClick={() => setRecording((r) => !r)}
        >
          <span className="hotkey-label">Run / Pause</span>
          <span className="hotkey-keys">{recording ? "Press the new keys…" : hotkey ? formatHotkey(current) : "…"}</span>
          <span className="hotkey-action">{recording ? "Esc to cancel" : "Click to change"}</span>
        </button>
        {error && <div className="modal-error">{error}</div>}
        <div className="modal-actions">
          {current && (
            <button type="button" className="btn-small" disabled={busy || recording} onClick={() => save("")}>
              Turn off
            </button>
          )}
          {hotkey && current !== hotkey.default && (
            <button type="button" className="btn-small" disabled={busy || recording} onClick={() => save(hotkey.default)}>
              Use {formatHotkey(hotkey.default)}
            </button>
          )}
          <span className="spacer" />
          <button type="button" className="btn-small primary-blue" onClick={onClose}>
            Done
          </button>
        </div>
      </div>
    </div>
  );
}
