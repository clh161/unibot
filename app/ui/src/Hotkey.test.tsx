// The Run / Pause hotkey: how shortcuts read, and the dialog that records one,
// against the browser preview's simulated backend. jsdom is not a Mac, so
// shortcuts read as on Windows.
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { formatHotkey, hotkeyFromEvent } from "./Hotkey";

afterEach(cleanup);

const press = (code: string, mods: Partial<Record<"ctrlKey" | "altKey" | "shiftKey" | "metaKey", boolean>> = {}) => ({
  code,
  ctrlKey: false,
  altKey: false,
  shiftKey: false,
  metaKey: false,
  ...mods,
});

describe("hotkey text", () => {
  it("reads shortcuts as the keyboard shows them", () => {
    expect(formatHotkey("Alt+Shift+Space")).toBe("Alt+Shift+Space");
    expect(formatHotkey("Ctrl+Super+KeyR")).toBe("Ctrl+Win+R");
    expect(formatHotkey("Ctrl+Digit1")).toBe("Ctrl+1");
    expect(formatHotkey("F8")).toBe("F8");
    expect(formatHotkey("")).toBe("Off");
  });

  it("turns a key press into a shortcut, and waits while only modifiers are down", () => {
    expect(hotkeyFromEvent(press("KeyR", { altKey: true, shiftKey: true }))).toBe("Alt+Shift+KeyR");
    expect(hotkeyFromEvent(press("Space", { metaKey: true, ctrlKey: true }))).toBe("Ctrl+Super+Space");
    expect(hotkeyFromEvent(press("ShiftLeft", { shiftKey: true }))).toBeNull();
    expect(hotkeyFromEvent(press("MetaRight", { metaKey: true }))).toBeNull();
  });
});

async function openDialog() {
  window.history.replaceState(null, "", "/");
  localStorage.clear();
  vi.resetModules();
  const { default: App } = await import("./App");
  render(<App />);
  await waitFor(() => expect(screen.getByLabelText("Hotkey")).toBeTruthy());
  fireEvent.click(screen.getByLabelText("Hotkey"));
  await waitFor(() => expect(document.querySelector(".hotkey-keys")!.textContent).toBe("Alt+Shift+Space"));
}

describe("hotkey dialog", () => {
  it("records a new shortcut and shows it on the Run button", async () => {
    await openDialog();
    fireEvent.click(screen.getByLabelText("Change hotkey"));
    expect(document.querySelector(".hotkey-keys")!.textContent).toBe("Press the new keys…");
    fireEvent.keyDown(window, { code: "ShiftLeft", key: "Shift", shiftKey: true });
    fireEvent.keyDown(window, { code: "KeyR", key: "R", ctrlKey: true, shiftKey: true });
    await waitFor(() => expect(document.querySelector(".hotkey-keys")!.textContent).toBe("Ctrl+Shift+R"));
    expect(screen.getByLabelText("Run").getAttribute("title")).toBe("Run (Ctrl+Shift+R)");
    fireEvent.click(screen.getByText("Use Alt+Shift+Space"));
    await waitFor(() => expect(document.querySelector(".hotkey-keys")!.textContent).toBe("Alt+Shift+Space"));
  });

  it("Escape stops recording without closing the dialog, then closes it", async () => {
    await openDialog();
    fireEvent.click(screen.getByLabelText("Change hotkey"));
    fireEvent.keyDown(window, { code: "Escape", key: "Escape" });
    expect(document.querySelector(".hotkey-keys")!.textContent).toBe("Alt+Shift+Space");
    expect(document.querySelector(".hotkey-dialog")).not.toBeNull();
    fireEvent.keyDown(window, { code: "Escape", key: "Escape" });
    expect(document.querySelector(".hotkey-dialog")).toBeNull();
  });

  it("turns the hotkey off, and keeps the old one when another app has the new one", async () => {
    await openDialog();
    fireEvent.click(screen.getByLabelText("Change hotkey"));
    fireEvent.keyDown(window, { code: "Space", key: " ", metaKey: true });
    await waitFor(() => expect(screen.getByText(/another app may already use it/)).toBeTruthy());
    expect(document.querySelector(".hotkey-keys")!.textContent).toBe("Alt+Shift+Space");
    fireEvent.click(screen.getByText("Turn off"));
    await waitFor(() => expect(document.querySelector(".hotkey-keys")!.textContent).toBe("Off"));
    expect(screen.getByLabelText("Run").getAttribute("title")).not.toContain("(");
  });
});
