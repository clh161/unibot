// The Rules editor's colour controls, against a stub backend and a
// two-colour snapshot (jsdom has no canvas, so pixels are made by hand).
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { RuleProfile } from "./model";

const W = 390, H = 690;
const DARK: [number, number, number] = [0x38, 0x39, 0x41];
const RED: [number, number, number] = [200, 30, 40];

const saved: string[] = [];
let stored: RuleProfile;
/** The rule file's revision on "disk"; bumped by saves and outside edits. */
let revision = 1;

vi.mock("../backend", () => ({
  isMock: false,
  isStale: (e: unknown) => String(e).includes("stale:"),
  backend: {
    loadRules: async () => ({ json: JSON.stringify(stored), revision: String(revision) }),
    saveRules: async (_key: string, json: string, expected: string | null) => {
      if (expected !== null && expected !== String(revision)) throw new Error("stale: changed");
      saved.push(json);
      stored = JSON.parse(json) as RuleProfile;
      revision++;
      return { revision: String(revision), skipped: [] };
    },
    rulesRevision: async () => String(revision),
    settings: async () => ({ snapshots: {} }),
    listSnapshots: async () => [],
    saveSnapshotChoice: async () => {},
    captureSnapshot: async () => { throw new Error("no capture in tests"); },
    deleteSnapshot: async () => {},
  },
}));

// Top half dark grey, bottom half red.
vi.mock("./snapshots", () => {
  const data = new Uint8ClampedArray(W * H * 4);
  for (let y = 0; y < H; y++) {
    for (let x = 0; x < W; x++) {
      const c = y < H / 2 ? [0x38, 0x39, 0x41] : [200, 30, 40];
      data.set([...c, 255], (y * W + x) * 4);
    }
  }
  const snap = { id: "blank", name: "Test", frame: { width: W, height: H, data }, url: "data:image/gif;base64,R0lGODlhAQABAAAAACw=", width: W, height: H };
  return {
    SNAP_W: W,
    SNAP_H: H,
    blankSnapshot: () => snap,
    sampleSnapshots: () => [],
    decodeSnapshot: async () => snap,
  };
});

const regionRule = {
  id: "tap",
  name: "Tap button",
  enabled: true,
  when: { all: [{ region: { rect: { x: 0.1, y: 0.1, width: 0.2, height: 0.1 }, rgb: DARK, tolerance: 10, minPixels: 20 } }] },
  do: { click: { target: { found: { offset: { x: 0, y: 0 } } } } },
  then: { wait: { ms: 0 } },
  cooldownMs: 0,
};
const emptyRule = { ...regionRule, id: "empty", name: "Empty rule", when: { all: [] }, do: { click: { target: { fixed: { x: 0.5, y: 0.5 } } } } };

const lastSaved = () => JSON.parse(saved[saved.length - 1]) as RuleProfile;

async function openEditor() {
  const { default: RulesView } = await import("./RulesView");
  render(<RulesView owner={{ key: "test", title: "Test", subtitle: "", windowApp: null }} />);
  await waitFor(() => expect(document.querySelector(".stage")).not.toBeNull());
  // Map the snapshot 1:1 to window points for pointer events.
  document.querySelector<HTMLElement>(".stage")!.getBoundingClientRect = () =>
    ({ left: 0, top: 0, width: W, height: H, right: W, bottom: H, x: 0, y: 0, toJSON() {} }) as DOMRect;
}

const stage = () => document.querySelector<HTMLElement>(".stage")!;
function clickStage(x: number, y: number) {
  fireEvent.pointerDown(stage(), { clientX: x, clientY: y, pointerId: 1 });
  fireEvent.pointerUp(stage(), { clientX: x, clientY: y, pointerId: 1 });
}

beforeEach(() => {
  saved.length = 0;
  revision = 1;
  stored = { name: "Test", referenceSize: [W, H], rules: [regionRule, emptyRule] } as unknown as RuleProfile;
  // jsdom has no 2D canvas; the editor only paints overlays with it.
  HTMLCanvasElement.prototype.getContext = (() =>
    new Proxy({}, {
      get: (_t, k) => (k === "createImageData" ? (w: number, h: number) => ({ data: new Uint8ClampedArray(w * h * 4) }) : () => {}),
    })) as unknown as typeof HTMLCanvasElement.prototype.getContext;
});
afterEach(cleanup);

describe("region colour", () => {
  it("shows the colour a region searches for, with ways to change it", async () => {
    await openEditor();
    expect(screen.queryByText("Screens")).toBeNull();
    expect(screen.queryByText("Only on screen")).toBeNull();
    expect(screen.getByText(/Region has #383941/)).toBeTruthy();
    expect((screen.getByLabelText("Hex colour of check 1") as HTMLInputElement).value).toBe("#383941");
    expect(screen.getByRole("button", { name: "Change colour of check 1" })).toBeTruthy();
    expect(screen.getByRole("button", { name: /Pick from snapshot/ })).toBeTruthy();
  });

  it("clicking the swatch then the snapshot sets that check's colour", async () => {
    await openEditor();
    fireEvent.click(screen.getByRole("button", { name: "Change colour of check 1" }));
    expect(stage().querySelector(".tool-banner")?.textContent).toMatch(/set the colour check 1 searches for/);
    clickStage(100, 600); // the red half
    expect(screen.getByText(/Region has #C81E28/)).toBeTruthy();
    // One pick, then the tool turns off and nothing else is added.
    expect(stage().querySelector(".tool-banner")).toBeNull();
    expect(document.querySelectorAll(".check").length).toBe(1);
    await waitFor(() => expect((lastSaved().rules[0].when as { all: { region: { rgb: number[] } }[] }).all[0].region.rgb).toEqual(RED));
  });

  it("the Pick from snapshot button works the same way", async () => {
    await openEditor();
    fireEvent.click(screen.getByRole("button", { name: /Pick from snapshot/ }));
    expect(screen.getByRole("button", { name: /Click the snapshot/ })).toBeTruthy();
    clickStage(10, 650);
    expect(screen.getByText(/Region has #C81E28/)).toBeTruthy();
  });

  it("accepts a typed hex colour and ignores a half-typed one", async () => {
    await openEditor();
    const input = screen.getByLabelText("Hex colour of check 1") as HTMLInputElement;
    fireEvent.change(input, { target: { value: "#12" } });
    expect(input.className).toMatch(/bad/);
    expect(screen.getByText(/Region has #383941/)).toBeTruthy();
    fireEvent.change(input, { target: { value: "ff8800" } });
    expect(screen.getByText(/Region has #FF8800/)).toBeTruthy();
  });

  it("keeps the tool hint over the snapshot so nothing below moves", async () => {
    await openEditor();
    fireEvent.click(screen.getByRole("button", { name: /^Region$/ }));
    expect(stage().querySelector(".tool-banner")?.textContent).toMatch(/Press on the colour to search for/);
  });
});

describe("click where found", () => {
  it("a rule's first region switches Do to Click where found", async () => {
    await openEditor();
    fireEvent.click(screen.getByText("Empty rule"));
    expect(screen.getByRole("button", { name: "Click a fixed point" }).className).toBe("on");
    fireEvent.click(screen.getByRole("button", { name: "+ Region" }));
    act(() => {
      fireEvent.pointerDown(stage(), { clientX: 20, clientY: 20, pointerId: 1 });
      fireEvent.pointerMove(stage(), { clientX: 120, clientY: 90, pointerId: 1 });
    });
    fireEvent.pointerUp(stage(), { clientX: 120, clientY: 90, pointerId: 1 });
    expect(screen.getByText(/Region has #383941/)).toBeTruthy();
    expect(screen.getByRole("button", { name: "Click where found" }).className).toBe("on");
  });

  it("offsets the click in X as well as Y", async () => {
    await openEditor();
    const x = screen.getByLabelText("offset X") as HTMLInputElement;
    fireEvent.change(x, { target: { value: "39" } });
    fireEvent.change(screen.getByLabelText("offset Y"), { target: { value: "-69" } });
    await waitFor(() =>
      expect(lastSaved().rules[0].do.click.target).toEqual({ found: { offset: { x: 0.1, y: -0.1 } } }),
    );
  });

  it("lets Do pick which condition's position to click, by a stable id", async () => {
    const pixel = { pixel: { point: { x: 0.5, y: 0.8 }, rgb: RED, tolerance: 10 } };
    stored.rules[0] = { ...regionRule, when: { all: [...regionRule.when.all, pixel] } } as unknown as RuleProfile["rules"][0];
    await openEditor();
    const picker = screen.getByLabelText("Click where this condition is found") as HTMLSelectElement;
    // Old rules with no choice click the first region.
    expect(picker.value).toBe("0");
    expect([...picker.options].map((o) => o.text)).toEqual(["#1 Region #383941", "#2 Pixel (195, 552)"]);
    expect(document.querySelectorAll(".check")[0].querySelector(".clicks-tag")).not.toBeNull();
    expect(screen.getByText(/The bot would click \(78, 103\)/)).toBeTruthy();

    fireEvent.change(picker, { target: { value: "1" } });
    expect(screen.getByText(/The bot would click \(195, 552\)/)).toBeTruthy();
    expect(document.querySelectorAll(".check")[1].querySelector(".clicks-tag")).not.toBeNull();
    expect(stage().querySelector(".target.live text")?.textContent).toBe("clicks here");
    await waitFor(() => {
      const rule = lastSaved().rules[0];
      const items = (rule.when as { all: Record<string, { id?: string }>[] }).all;
      expect(items.map((c) => Object.values(c)[0].id)).toEqual(["c-1", "c-2"]);
      expect(rule.do.click.target).toEqual({ found: { offset: { x: 0, y: 0 }, from: "c-2" } });
    });
  });
});

describe("region area", () => {
  const num = (label: string) => (screen.getByLabelText(`${label} of check 1`) as HTMLInputElement).value;
  const area = () => [num("X"), num("Y"), num("W"), num("H")].join(",");
  const savedRect = () => (lastSaved().rules[0].when as { all: { region: { rect: unknown } }[] }).all[0].region.rect;

  it("shows the area in points and lets you type a new one", async () => {
    await openEditor();
    expect(area()).toBe("39,69,78,69");
    fireEvent.change(screen.getByLabelText("W of check 1"), { target: { value: "100" } });
    expect(area()).toBe("39,69,100,69");
    // Kept inside the window.
    fireEvent.change(screen.getByLabelText("X of check 1"), { target: { value: "380" } });
    expect(area()).toBe("380,69,10,69");
    await waitFor(() => expect(savedRect()).toEqual({ x: 0.9744, y: 0.1, width: 0.0256, height: 0.1 }));
  });

  it("Redraw replaces the area and keeps the colour", async () => {
    await openEditor();
    fireEvent.click(screen.getByRole("button", { name: "Redraw area" }));
    expect(stage().querySelector(".tool-banner")?.textContent).toMatch(/new area for check 1. Its colour stays/);
    fireEvent.pointerDown(stage(), { clientX: 200.5, clientY: 100.5, pointerId: 1 });
    fireEvent.pointerMove(stage(), { clientX: 300.5, clientY: 200.5, pointerId: 1 });
    fireEvent.pointerUp(stage(), { clientX: 300.5, clientY: 200.5, pointerId: 1 });
    expect(area()).toBe("200,100,101,101");
    expect(screen.getByText(/Region has #383941/)).toBeTruthy();
    expect(document.querySelectorAll(".check").length).toBe(1);
    expect(stage().querySelector(".tool-banner")).toBeNull();
  });

  it("drags a corner to resize and the box to move", async () => {
    await openEditor();
    // Handles show only on the focused check.
    expect(screen.queryByTestId("handle-se")).toBeNull();
    fireEvent.click(document.querySelector(".check")!);
    fireEvent.pointerDown(screen.getByTestId("handle-se"), { clientX: 117, clientY: 138, pointerId: 1 });
    fireEvent.pointerMove(stage(), { clientX: 137, clientY: 148, pointerId: 1 });
    fireEvent.pointerUp(stage(), { clientX: 137, clientY: 148, pointerId: 1 });
    expect(area()).toBe("39,69,98,79");

    fireEvent.pointerDown(stage().querySelector(".marker .region-rect")!, { clientX: 60, clientY: 90, pointerId: 1 });
    fireEvent.pointerMove(stage(), { clientX: 70, clientY: 100, pointerId: 1 });
    fireEvent.pointerUp(stage(), { clientX: 70, clientY: 100, pointerId: 1 });
    expect(area()).toBe("49,79,98,79");
    expect(screen.getByText(/Region has #383941/)).toBeTruthy();
  });
});

describe("changes made outside the Rules tab", () => {
  /** An AI client saves a new rule file while the tab is open. */
  const outsideEdit = (name: string) => {
    stored = { ...stored, rules: [{ ...regionRule, name }] } as unknown as RuleProfile;
    revision += 10;
  };

  it("loads them when there are no unsaved edits, without saving them back", async () => {
    await openEditor();
    act(() => outsideEdit("Made by AI"));
    await waitFor(() => expect(screen.getAllByText("Made by AI").length).toBeGreaterThan(0), { timeout: 3000 });
    expect(screen.getByText(/Updated from outside the Rules tab/)).toBeTruthy();
    await new Promise((r) => setTimeout(r, 400));
    expect(saved).toEqual([]);
  });

  it("asks which copy to keep when both changed, and keeps mine on request", async () => {
    await openEditor();
    const input = screen.getByLabelText("Hex colour of check 1") as HTMLInputElement;
    act(() => outsideEdit("Made by AI"));
    fireEvent.change(input, { target: { value: "ff8800" } });
    const banner = await screen.findByRole("alert", {}, { timeout: 3000 });
    expect(banner.textContent).toMatch(/changed outside the Rules tab/);
    expect(saved).toEqual([]);
    fireEvent.click(screen.getByRole("button", { name: "Keep my edits" }));
    await waitFor(() => expect(saved.length).toBe(1));
    expect(lastSaved().rules[0].name).toBe("Tap button");
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("uses the new rules on request and drops the unsaved edit", async () => {
    await openEditor();
    act(() => outsideEdit("Made by AI"));
    fireEvent.change(screen.getByLabelText("Hex colour of check 1"), { target: { value: "ff8800" } });
    await screen.findByRole("alert", {}, { timeout: 3000 });
    fireEvent.click(screen.getByRole("button", { name: "Use the new rules" }));
    await waitFor(() => expect(screen.getAllByText("Made by AI").length).toBeGreaterThan(0));
    expect(screen.queryByRole("alert")).toBeNull();
    await new Promise((r) => setTimeout(r, 400));
    expect(saved).toEqual([]);
  });
});
