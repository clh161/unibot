// The Control tab's profile flows, run against the browser preview's
// simulated backend (the same one `npm run dev` uses).
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

/** A fresh app and simulated backend, opened at `?query`. */
async function openApp(query = "") {
  window.history.replaceState(null, "", `/${query}`);
  vi.resetModules();
  const { default: App } = await import("./App");
  render(<App />);
  await waitFor(() => expect(document.querySelector(".dropdown-trigger")).not.toBeNull());
}

const trigger = () => document.querySelector<HTMLButtonElement>(".dropdown-trigger")!;
const currentProfile = () => trigger().querySelector(".dropdown-label")!.textContent;

function openMenu() {
  fireEvent.click(trigger());
  return screen.getByRole("listbox");
}

async function dialog() {
  const form = document.querySelector<HTMLFormElement>(".modal");
  expect(form).not.toBeNull();
  // Wait for the window scan (the list is disabled until it ends), which also picks a default app.
  await waitFor(() => expect((within(form!).getByRole("combobox") as HTMLSelectElement).disabled).toBe(false));
  return within(form!);
}

beforeEach(() => localStorage.clear());
afterEach(cleanup);

describe("profiles", () => {
  it("creates a profile, selects it, and lists it in the menu", async () => {
    await openApp();
    fireEvent.click(within(openMenu()).getByText("New profile"));
    const d = await dialog();
    expect(d.getByRole("heading").textContent).toBe("New profile");
    // The first open app is picked.
    expect((d.getByRole("combobox") as HTMLSelectElement).value).toBe("Finder");

    const create = d.getByRole("button", { name: "Create profile" }) as HTMLButtonElement;
    expect(create.disabled).toBe(true);
    fireEvent.change(d.getByLabelText("Name"), { target: { value: "  Test Game " } });
    fireEvent.change(d.getByRole("combobox"), { target: { value: "Safari" } });
    expect(create.disabled).toBe(false);
    fireEvent.click(create);

    await waitFor(() => expect(currentProfile()).toBe("Test Game"));
    expect(document.querySelector(".modal")).toBeNull();
    const menu = openMenu();
    expect(within(menu).getByText("Colour rules · Safari")).toBeTruthy();
    expect(within(menu).getByTitle("Edit Test Game")).toBeTruthy();
  });

  it("can type an app that has no window open", async () => {
    await openApp();
    fireEvent.click(within(openMenu()).getByText("New profile"));
    const d = await dialog();
    fireEvent.change(d.getByLabelText("Name"), { target: { value: "Desk game" } });
    fireEvent.change(d.getByRole("combobox"), { target: { value: "__other" } });
    fireEvent.change(d.getByPlaceholderText("App name, e.g. Safari"), { target: { value: "Steam Deck Link" } });
    fireEvent.click(d.getByRole("button", { name: "Create profile" }));
    await waitFor(() => expect(currentProfile()).toBe("Desk game"));
    expect(within(openMenu()).getByText("Colour rules · Steam Deck Link")).toBeTruthy();
  });

  it("starts with an empty My game profile", async () => {
    await openApp();
    expect(currentProfile()).toBe("My game");
  });

  it("renames a profile and points it at another window", async () => {
    await openApp("?profile=sample-idle-game");
    expect(currentProfile()).toBe("Sample idle game");
    fireEvent.click(within(openMenu()).getByTitle("Edit Sample idle game"));
    const d = await dialog();
    expect(d.getByRole("heading").textContent).toBe("Edit Sample idle game");
    expect((d.getByLabelText("Name") as HTMLInputElement).value).toBe("Sample idle game");

    fireEvent.change(d.getByLabelText("Name"), { target: { value: "Tower game" } });
    fireEvent.change(d.getByRole("combobox"), { target: { value: "Safari" } });
    fireEvent.click(d.getByRole("button", { name: "Save" }));

    await waitFor(() => expect(currentProfile()).toBe("Tower game"));
    const menu = openMenu();
    expect(within(menu).queryByText("Sample idle game")).toBeNull();
    expect(within(menu).getByText("Colour rules · Safari")).toBeTruthy();
  });

  it("deletes a profile only on the second click, then falls back to the first profile", async () => {
    await openApp("?profile=sample-idle-game");
    localStorage.setItem("unibot.rules.sample-idle-game.v1", "{}");
    fireEvent.click(within(openMenu()).getByTitle("Edit Sample idle game"));
    const d = await dialog();

    fireEvent.click(d.getByRole("button", { name: "Delete profile" }));
    // Armed, not deleted yet.
    expect(document.querySelector(".modal")).not.toBeNull();
    fireEvent.click(d.getByRole("button", { name: "Click again to delete rules and snapshots" }));

    await waitFor(() => expect(currentProfile()).toBe("My game"));
    expect(within(openMenu()).queryByText("Sample idle game")).toBeNull();
    expect(localStorage.getItem("unibot.rules.sample-idle-game.v1")).toBeNull();
  });

  it("disarms delete after three seconds", async () => {
    await openApp("?profile=sample-idle-game");
    fireEvent.click(within(openMenu()).getByTitle("Edit Sample idle game"));
    const d = await dialog();
    vi.useFakeTimers();
    try {
      fireEvent.click(d.getByRole("button", { name: "Delete profile" }));
      expect(d.getByRole("button", { name: "Click again to delete rules and snapshots" })).toBeTruthy();
      act(() => vi.advanceTimersByTime(3100));
      expect(d.getByRole("button", { name: "Delete profile" })).toBeTruthy();
    } finally {
      vi.useRealTimers();
    }
  });

  it("lets every profile be edited", async () => {
    await openApp();
    const menu = openMenu();
    expect(within(menu).getByTitle("Edit My game")).toBeTruthy();
    expect(within(menu).getByTitle("Edit Sample idle game")).toBeTruthy();
  });

  it("with no profiles, cannot run and asks for a new one", async () => {
    await openApp("?empty");
    expect(currentProfile()).toBe("No profile");
    await waitFor(() => expect((screen.getByRole("button", { name: /Run/ }) as HTMLButtonElement).disabled).toBe(true));
    fireEvent.click(screen.getByRole("button", { name: "Rules" }));
    expect(screen.getByText(/Make a profile first/)).toBeTruthy();
  });

  it("reopens on the tab that was open last time", async () => {
    await openApp("?empty");
    fireEvent.click(screen.getByRole("button", { name: "Rules" }));
    cleanup();
    // The profile menu lives on the Control tab, so wait for the Rules tab instead.
    window.history.replaceState(null, "", "/?empty");
    vi.resetModules();
    const { default: App } = await import("./App");
    render(<App />);
    await waitFor(() => expect(screen.getByText(/Make a profile first/)).toBeTruthy());

    fireEvent.click(screen.getByRole("button", { name: "Control" }));
    cleanup();
    await openApp("?empty");
    expect(screen.queryByText(/Make a profile first/)).toBeNull();
  });

  it("runs and pauses from the header", async () => {
    await openApp();
    const run = () => screen.getByRole("button", { name: "Run" }) as HTMLButtonElement;
    const pause = () => screen.getByRole("button", { name: "Pause" }) as HTMLButtonElement;
    await waitFor(() => expect(run().disabled).toBe(false));
    expect(pause().disabled).toBe(true);

    fireEvent.click(run());
    await waitFor(() => expect(pause().disabled).toBe(false));
    expect(run().disabled).toBe(true);
    expect(run().title).toBe("Running");

    fireEvent.click(pause());
    await waitFor(() => expect(run().disabled).toBe(false));
  });

  it("keeps Run and Pause in the header on the Rules tab", async () => {
    await openApp("?empty");
    fireEvent.click(screen.getByRole("button", { name: "Rules" }));
    expect(screen.getByText(/Make a profile first/)).toBeTruthy();
    const run = screen.getByRole("button", { name: "Run" }) as HTMLButtonElement;
    expect(run.disabled).toBe(true);
    expect(run.title).toBe("Make a profile first");
    expect((screen.getByRole("button", { name: "Pause" }) as HTMLButtonElement).disabled).toBe(true);
  });

  it("locks the profile menu while running", async () => {
    await openApp("?running");
    await waitFor(() => expect(trigger().disabled).toBe(true));
    expect(trigger().title).toBe("Pause to switch profile");
  });

  it("closes the dialog on Cancel without changes", async () => {
    await openApp();
    fireEvent.click(within(openMenu()).getByText("New profile"));
    const d = await dialog();
    fireEvent.change(d.getByLabelText("Name"), { target: { value: "Never mind" } });
    fireEvent.click(d.getByRole("button", { name: "Cancel" }));
    expect(document.querySelector(".modal")).toBeNull();
    expect(within(openMenu()).queryByText("Never mind")).toBeNull();
  });
});

describe("simulated backend", () => {
  async function fresh(query = "") {
    window.history.replaceState(null, "", `/${query}`);
    vi.resetModules();
    return (await import("./backend")).mockBackend();
  }

  it("gives each new profile a unique, file-safe key", async () => {
    const b = await fresh();
    expect(await b.createProfile("Test Game!", "Safari")).toBe("test-game");
    expect(await b.createProfile("Test  Game", "Safari")).toBe("test-game-2");
    expect(await b.createProfile("My game", "Safari")).toBe("my-game-2");
    expect(await b.createProfile("!!!", "Safari")).toBe("profile");
    await expect(b.createProfile("   ", "Safari")).rejects.toThrow("Give the profile a name.");
  });

  it("refuses to delete the profile that is running, or an unknown one", async () => {
    const b = await fresh("?running&profile=my-game");
    await expect(b.deleteProfile("my-game")).rejects.toThrow("Pause the bot");
    await b.pause();
    await expect(b.deleteProfile("missing")).rejects.toThrow("Unknown profile");
    await b.deleteProfile("my-game");
    expect((await b.view()).profiles.map((p) => p.key)).not.toContain("my-game");
  });

  it("cannot run once every profile is deleted", async () => {
    const b = await fresh();
    await b.deleteProfile("my-game");
    await b.deleteProfile("sample-idle-game");
    const view = await b.view();
    expect(view.profile).toBe("");
    expect(view.canRun).toBe(false);
    await b.run();
    expect((await b.view()).state).toBe("paused");
  });

  it("does not switch profile while running", async () => {
    const b = await fresh("?running");
    expect(await b.selectProfile("sample-idle-game")).toBe(false);
    await b.pause();
    expect(await b.selectProfile("sample-idle-game")).toBe(true);
    expect((await b.view()).profile).toBe("sample-idle-game");
  });

  it("remembers the snapshot picked per profile until the profile is deleted", async () => {
    const b = await fresh();
    await b.saveSnapshotChoice("my-game", "snap-2");
    await b.saveSnapshotChoice("sample-idle-game", "snap-7");
    // A later launch reads the same choices.
    expect((await (await fresh()).settings()).snapshots).toEqual({ "my-game": "snap-2", "sample-idle-game": "snap-7" });

    await b.saveSnapshotChoice("sample-idle-game", null);
    await b.deleteProfile("my-game");
    expect((await b.settings()).snapshots).toEqual({});
  });

  it("starts a new profile's rules empty and keeps what is saved", async () => {
    const b = await fresh();
    const key = await b.createProfile("Fresh", "Safari");
    const first = await b.loadRules(key);
    expect(JSON.parse(first.json)).toEqual({ name: "Fresh", referenceSize: [390, 690], screens: [], rules: [] });
    const saved = await b.saveRules(key, '{"name":"Edited","screens":[],"rules":[]}', first.revision);
    const again = await b.loadRules(key);
    expect(JSON.parse(again.json).name).toBe("Edited");
    expect(again.revision).toBe(saved.revision);
    expect(await b.rulesRevision(key)).toBe(saved.revision);
    // A save from the old revision is refused as stale.
    await expect(b.saveRules(key, '{"name":"Old","screens":[],"rules":[]}', first.revision)).rejects.toThrow(/stale:/);
  });
});

describe("app identity", () => {
  it("shows no Dev badge in the released app", async () => {
    await openApp();
    expect(document.querySelector(".dev-badge")).toBeNull();
  });

  it("marks a dev build and names it in the permission steps", async () => {
    await openApp("?dev&norec");
    expect(document.querySelector(".dev-badge")?.textContent).toBe("Dev");
    expect(screen.getByText("Allow Unibot Dev to see the game")).not.toBeNull();
    expect(screen.getByRole("button", { name: "Restart Unibot Dev" })).not.toBeNull();
  });
});

describe("connect AI", () => {
  it("shows the Claude Code line and adds Claude Desktop on the second click", async () => {
    localStorage.removeItem("unibot.ai.desktop");
    await openApp();
    fireEvent.click(screen.getByRole("button", { name: "Connect AI" }));
    expect(await screen.findByText(/claude mcp add --scope user unibot -- .* mcp/)).toBeTruthy();
    expect(screen.getByText(/It cannot click/)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Add to Claude Desktop" }));
    fireEvent.click(await screen.findByRole("button", { name: /Click again/ }));
    expect(await screen.findByText(/Restart Claude Desktop/)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Done" }));
    expect(screen.queryByRole("dialog", { name: "Connect AI" })).toBeNull();
  });
});
