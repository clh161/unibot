import { describe, expect, it } from "vitest";
import {
  checkItems,
  clickFrom,
  clickIndex,
  withIds,
  colorAt,
  colorDiff,
  enginePick,
  evaluate,
  evaluateRule,
  explainCheck,
  explainRule,
  hex,
  newRule,
  parseHex,
  reshapeRect,
  withColor,
  ruleVerdict,
  screenVerdict,
  starterProfile,
  toleranceFix,
  uid,
  type Check,
  type Frame,
  type Pt,
  type RGB,
  type Rule,
  type RuleProfile,
  type Screen,
} from "./model";

/* ---------- helpers ---------- */

const W = 10;
const H = 10;

/** A W×H frame filled with one colour. */
function frameOf(rgb: RGB): Frame {
  const data = new Uint8ClampedArray(W * H * 4);
  for (let i = 0; i < W * H; i++) data.set([...rgb, 255], i * 4);
  return { width: W, height: H, data };
}

/** Paint pixel (x, y) in window pixels. */
function paint(frame: Frame, x: number, y: number, rgb: RGB): Frame {
  frame.data.set([...rgb, 255], (y * frame.width + x) * 4);
  return frame;
}

/** The centre of pixel (x, y) as a window fraction. */
const at = (x: number, y: number): Pt => ({ x: (x + 0.5) / W, y: (y + 0.5) / H });

const pixel = (pt: Pt, rgb: RGB, tolerance = 0): Check => ({ pixel: { point: pt, rgb, tolerance } });

const profileWith = (rules: Rule[], screens: Screen[] = []): RuleProfile => ({
  name: "Test",
  referenceSize: [W, H],
  screens,
  rules,
});

function rule(id: string, when: Check, extra: Partial<Rule> = {}): Rule {
  return {
    id,
    name: id,
    enabled: true,
    screen: null,
    when,
    do: { click: { target: { fixed: { x: 0.5, y: 0.5 } } } },
    then: "nothing",
    cooldownMs: 0,
    ...extra,
  };
}

const BLUE: RGB = [0, 0, 255];
const RED: RGB = [255, 0, 0];

/* ---------- colours ---------- */

describe("colours", () => {
  it("measures difference as the largest channel gap, like the Rust engine", () => {
    expect(colorDiff([10, 20, 30], [10, 20, 30])).toBe(0);
    expect(colorDiff([10, 20, 30], [15, 12, 30])).toBe(8);
    expect(colorDiff([0, 0, 0], [255, 1, 1])).toBe(255);
  });

  it("formats colours as upper-case hex", () => {
    expect(hex([200, 84, 15])).toBe("#C8540F");
    expect(hex([0, 0, 0])).toBe("#000000");
  });

  it("reads the pixel under a point and nothing outside the window", () => {
    const f = paint(frameOf(BLUE), 3, 7, RED);
    expect(colorAt(f, at(3, 7))).toEqual(RED);
    expect(colorAt(f, at(0, 0))).toEqual(BLUE);
    expect(colorAt(f, { x: 1, y: 0.5 })).toBeNull();
    expect(colorAt(f, { x: -0.01, y: 0.5 })).toBeNull();
    expect(colorAt(f, { x: Number.NaN, y: 0.5 })).toBeNull();
  });
});

/* ---------- checks ---------- */

describe("pixel checks", () => {
  const f = paint(frameOf(BLUE), 5, 5, [100, 100, 100]);

  it("passes on the exact colour at tolerance 0", () => {
    const o = evaluate(f, pixel(at(5, 5), [100, 100, 100]), profileWith([]));
    expect(o).toMatchObject({ passed: true, diff: 0, actual: [100, 100, 100] });
  });

  it("passes up to and including the tolerance, fails one past it", () => {
    expect(evaluate(f, pixel(at(5, 5), [110, 100, 100], 10), profileWith([])).passed).toBe(true);
    const o = evaluate(f, pixel(at(5, 5), [111, 100, 100], 10), profileWith([]));
    expect(o).toMatchObject({ passed: false, diff: 11 });
  });

  it("fails when the point is outside the window", () => {
    expect(evaluate(f, pixel({ x: 1.2, y: 0.5 }, BLUE, 255), profileWith([])).passed).toBe(false);
  });
});

describe("region checks", () => {
  // A 2×2 red block at pixels (2..3, 4..5).
  const f = frameOf(BLUE);
  for (const [x, y] of [[2, 4], [3, 4], [2, 5], [3, 5]]) paint(f, x, y, RED);
  const region = (minPixels: number, tolerance = 0): Check => ({
    region: { rect: { x: 0, y: 0, width: 1, height: 1 }, rgb: RED, tolerance, minPixels },
  });

  it("counts matching pixels and aims at a matching pixel in their middle", () => {
    const o = evaluate(f, region(4), profileWith([]));
    expect(o.passed).toBe(true);
    expect(o.count).toBe(4);
    expect(o.found).toEqual(at(2, 4));
  });

  it("aims at the biggest patch, never the gap between two (like the Rust engine)", () => {
    // Row y=1: 3 px; row y=7: 5 px. The centre of all 8 is on row 4, which has no red.
    const rows = frameOf(BLUE);
    for (let x = 2; x < 5; x++) paint(rows, x, 1, RED);
    for (let x = 2; x < 7; x++) paint(rows, x, 7, RED);
    expect(evaluate(rows, region(1), profileWith([])).found).toEqual(at(4, 7));
    // A ring: its centre is not red, so the nearest ring pixel is used.
    const ring = frameOf(BLUE);
    for (let i = 1; i < 8; i++) for (const [x, y] of [[i, 1], [i, 7], [1, i], [7, i]]) paint(ring, x, y, RED);
    const p = evaluate(ring, region(1), profileWith([])).found!;
    expect(colorAt(ring, p)).toEqual(RED);
  });

  it("needs at least minPixels matches", () => {
    expect(evaluate(f, region(5), profileWith([]))).toMatchObject({ passed: false, count: 4 });
  });

  it("only looks inside its rectangle", () => {
    const left: Check = { region: { rect: { x: 0, y: 0, width: 0.2, height: 1 }, rgb: RED, tolerance: 0, minPixels: 1 } };
    expect(evaluate(f, left, profileWith([]))).toMatchObject({ passed: false, count: 0 });
  });
});

describe("screens and groups", () => {
  const f = paint(frameOf(BLUE), 0, 0, RED);
  const city: Screen = { id: "city", name: "City", check: pixel(at(0, 0), RED) };
  const shop: Screen = { id: "shop", name: "Shop", check: pixel(at(0, 0), [0, 255, 0]) };
  const p = profileWith([], [city, shop]);

  it("evaluates a screen by its own check", () => {
    expect(evaluate(f, { screen: { id: "city" } }, p).passed).toBe(true);
    expect(evaluate(f, { screen: { id: "shop" } }, p).passed).toBe(false);
    expect(evaluate(f, { screen: { id: "missing" } }, p).passed).toBe(false);
  });

  it("combines checks with all / any / not", () => {
    const yes = pixel(at(0, 0), RED);
    const no = pixel(at(0, 0), BLUE);
    expect(evaluate(f, { all: [yes, yes] }, p).passed).toBe(true);
    expect(evaluate(f, { all: [yes, no] }, p).passed).toBe(false);
    expect(evaluate(f, { any: [no, yes] }, p).passed).toBe(true);
    expect(evaluate(f, { any: [no, no] }, p).passed).toBe(false);
    expect(evaluate(f, { not: no }, p).passed).toBe(true);
    expect(evaluate(f, { not: yes }, p).passed).toBe(false);
  });

  it("stops on a screen that refers to itself instead of looping", () => {
    const loop: Screen = { id: "loop", name: "Loop", check: { screen: { id: "loop" } } };
    expect(evaluate(f, { screen: { id: "loop" } }, profileWith([], [loop])).passed).toBe(false);
  });
});

/* ---------- rules ---------- */

describe("evaluateRule", () => {
  const f = paint(frameOf(BLUE), 5, 5, RED);
  const hit = pixel(at(5, 5), RED);
  const miss = pixel(at(5, 5), [0, 255, 0]);

  it("matches and clicks its fixed point", () => {
    const r = rule("r", { all: [hit] }, { do: { click: { target: { fixed: { x: 0.25, y: 0.75 } } } } });
    expect(evaluateRule(f, r, profileWith([r]))).toMatchObject({ status: "match", target: { x: 0.25, y: 0.75 } });
  });

  it("clicks where a region found its colour, plus the offset", () => {
    const when: Check = { region: { rect: { x: 0, y: 0, width: 1, height: 1 }, rgb: RED, tolerance: 0, minPixels: 1 } };
    const r = rule("r", when, { do: { click: { target: { found: { offset: { x: 0, y: 0.1 } } } } } });
    const res = evaluateRule(f, r, profileWith([r]));
    expect(res.status).toBe("match");
    expect(res.target!.x).toBeCloseTo(0.55);
    expect(res.target!.y).toBeCloseTo(0.65);
  });

  it("reports no-target when the offset leaves the window", () => {
    const when: Check = { region: { rect: { x: 0, y: 0, width: 1, height: 1 }, rgb: RED, tolerance: 0, minPixels: 1 } };
    const r = rule("r", when, { do: { click: { target: { found: { offset: { x: 0, y: 0.6 } } } } } });
    expect(evaluateRule(f, r, profileWith([r])).status).toBe("no-target");
    expect(explainRule(f, r, profileWith([r]))).toBe("matched, but the click point is outside the window");
  });

  it("skips disabled rules, rules off their screen, and rules with no checks", () => {
    const off = rule("off", hit, { enabled: false });
    const screen: Screen = { id: "shop", name: "Shop", check: miss };
    const elsewhere = rule("elsewhere", hit, { screen: "shop" });
    const empty = rule("empty", { all: [] });
    const p = profileWith([off, elsewhere, empty], [screen]);
    expect(evaluateRule(f, off, p).status).toBe("disabled");
    expect(evaluateRule(f, elsewhere, p).status).toBe("off-screen");
    expect(evaluateRule(f, empty, p).status).toBe("no-match");
    expect(explainRule(f, off, p)).toBe("rule is off");
    expect(explainRule(f, elsewhere, p)).toBe('screen "Shop" is not showing');
    expect(explainRule(f, empty, p)).toBe("no checks yet");
  });

  it("lets the first matching rule from the top win, like the engine", () => {
    const a = rule("a", miss);
    const b = rule("b", hit);
    const c = rule("c", hit);
    expect(enginePick(f, profileWith([a, b, c]))).toBe("b");
    expect(enginePick(f, profileWith([c, b]))).toBe("c");
    expect(enginePick(f, profileWith([a]))).toBeNull();
  });
});

/* ---------- "why no match" and Allow ±N ---------- */

describe("explaining a failing check", () => {
  const f = paint(frameOf(BLUE), 5, 5, [100, 100, 100]);
  const p = profileWith([]);

  it("says nothing for a passing check", () => {
    expect(explainCheck(f, pixel(at(5, 5), [100, 100, 100]), p)).toBeNull();
  });

  it("calls a small miss 'off by N' and names the tolerance", () => {
    expect(explainCheck(f, pixel(at(5, 5), [112, 100, 100], 10), p)).toBe("colour is off by 12, tolerance is only ±10");
  });

  it("calls a large miss a different colour", () => {
    expect(explainCheck(f, pixel(at(5, 5), [200, 100, 100], 10), p)).toBe(
      "a different colour is here (off by 100, tolerance ±10)",
    );
  });

  it("treats 40 as the edge between drift and a different colour", () => {
    expect(explainCheck(f, pixel(at(5, 5), [140, 100, 100]), p)).toMatch(/^colour is off by 40/);
    expect(explainCheck(f, pixel(at(5, 5), [141, 100, 100]), p)).toMatch(/^a different colour is here \(off by 41/);
  });

  it("explains points outside the window, inverted checks, regions and screens", () => {
    expect(explainCheck(f, pixel({ x: 2, y: 0 }, BLUE), p)).toBe("the point is outside the window");
    expect(explainCheck(f, { not: pixel(at(5, 5), [103, 100, 100], 5) }, p)).toBe(
      "colour is present (off by 3, within ±5), but this check wants it absent",
    );
    const rect = { x: 0, y: 0, width: 1, height: 1 };
    expect(explainCheck(f, { region: { rect, rgb: RED, tolerance: 4, minPixels: 3 } }, p)).toBe("found 0 px within ±4, needs 3");
    expect(explainCheck(f, { not: { region: { rect, rgb: BLUE, tolerance: 4, minPixels: 1 } } }, p)).toBe(
      "the colour is present (99 px)",
    );
    const shop: Screen = { id: "shop", name: "Shop", check: pixel(at(0, 0), RED) };
    expect(explainCheck(f, { screen: { id: "shop" } }, profileWith([], [shop]))).toBe('screen "Shop" is not showing');
  });

  it("names the first failing check of a rule by its number", () => {
    const r = rule("r", { all: [pixel(at(0, 0), BLUE), pixel(at(5, 5), [105, 100, 100], 2)] });
    expect(explainRule(f, r, profileWith([r]))).toBe("check 2: colour is off by 5, tolerance is only ±2");
  });
});

describe("Allow ±N", () => {
  const f = paint(frameOf(BLUE), 5, 5, [100, 100, 100]);

  it("offers the tolerance a slightly-off pixel needs, and that tolerance makes it pass", () => {
    const check = pixel(at(5, 5), [117, 100, 100], 10);
    const fix = toleranceFix(f, check);
    expect(fix).toBe(17);
    // What the Allow ±N button saves.
    const fixed = pixel(at(5, 5), [117, 100, 100], fix!);
    expect(evaluate(f, fixed, profileWith([])).passed).toBe(true);
    expect(explainCheck(f, fixed, profileWith([]))).toBeNull();
  });

  it("offers nothing for passing checks, different colours, inverted checks or regions", () => {
    expect(toleranceFix(f, pixel(at(5, 5), [105, 100, 100], 10))).toBeNull();
    expect(toleranceFix(f, pixel(at(5, 5), [141, 100, 100], 10))).toBeNull();
    expect(toleranceFix(f, { not: pixel(at(5, 5), [117, 100, 100]) })).toBeNull();
    expect(
      toleranceFix(f, { region: { rect: { x: 0, y: 0, width: 1, height: 1 }, rgb: RED, tolerance: 0, minPixels: 1 } }),
    ).toBeNull();
    expect(toleranceFix(f, pixel({ x: 5, y: 5 }, BLUE))).toBeNull();
  });
});

/* ---------- test on every snapshot ---------- */

describe("test on every snapshot", () => {
  // Three snapshots: the button red, the button blue, and a dimmed copy.
  const snaps = {
    red: paint(frameOf(BLUE), 5, 5, RED),
    blue: frameOf(BLUE),
    dim: paint(frameOf(BLUE), 5, 5, [230, 0, 0]),
  };
  const tap = rule("tap", pixel(at(5, 5), RED, 10), { name: "Tap button" });
  const fallback = rule("fallback", pixel(at(0, 0), BLUE), { name: "Fallback" });

  it("gives each snapshot a verdict for the rule", () => {
    const p = profileWith([tap, fallback]);
    expect(ruleVerdict(snaps.red, tap, p)).toEqual({ ok: true, text: "clicks" });
    expect(ruleVerdict(snaps.blue, tap, p)).toEqual({
      ok: false,
      text: "check 1: a different colour is here (off by 255, tolerance ±10)",
    });
    expect(ruleVerdict(snaps.dim, tap, p)).toEqual({ ok: false, text: "check 1: colour is off by 25, tolerance is only ±10" });
  });

  it("says when a rule matches but one above it wins", () => {
    const p = profileWith([fallback, tap]);
    expect(ruleVerdict(snaps.red, tap, p)).toEqual({ ok: true, text: "matches, a rule above wins" });
    expect(ruleVerdict(snaps.red, fallback, p)).toEqual({ ok: true, text: "clicks" });
  });

  it("shows a screen as showing or not, and an empty screen never shows", () => {
    const screen: Screen = { id: "s", name: "S", check: { all: [pixel(at(5, 5), RED)] } };
    const empty: Screen = { id: "e", name: "E", check: { all: [] } };
    const p = profileWith([], [screen, empty]);
    expect(screenVerdict(snaps.red, screen, p)).toEqual({ ok: true, text: "showing" });
    expect(screenVerdict(snaps.blue, screen, p)).toEqual({ ok: false, text: "not showing" });
    expect(screenVerdict(snaps.red, empty, p)).toEqual({ ok: false, text: "not showing" });
  });
});

/* ---------- editing helpers ---------- */

describe("editing helpers", () => {
  it("shows a rule's when as a flat list", () => {
    const a = pixel(at(0, 0), RED);
    expect(checkItems({ all: [a, a] })).toHaveLength(2);
    expect(checkItems(a)).toEqual([a]);
  });

  it("makes unused ids", () => {
    expect(uid("rule", [])).toBe("rule-1");
    expect(uid("rule", ["rule-1", "rule-2", "rule-4"])).toBe("rule-3");
  });

  it("adds a new rule that is enabled, empty, clicks the centre and waits 0 ms", () => {
    const p = profileWith([rule("rule-1", { all: [] })]);
    const r = newRule(p);
    expect(r.id).toBe("rule-2");
    expect(r).toMatchObject({ enabled: true, screen: null, when: { all: [] }, cooldownMs: 0 });
    expect(r.do.click.target).toEqual({ fixed: { x: 0.5, y: 0.5 } });
    expect(r.then).toEqual({ wait: { ms: 100 } });
    expect(evaluateRule(frameOf(BLUE), r, p).status).toBe("no-match");
  });

  it("starts every profile with an empty rule file", () => {
    const first = starterProfile({ title: "My game" });
    expect(first).toEqual({ name: "My game", referenceSize: [390, 690], screens: [], rules: [] });
    // A fresh copy each time, so Reset cannot be changed by earlier edits.
    first.rules.push(newRule(first));
    expect(starterProfile({ title: "My game" }).rules).toEqual([]);
  });
});

describe("check colours", () => {
  it("parses hex with or without # and in short form", () => {
    expect(parseHex("#383941")).toEqual([0x38, 0x39, 0x41]);
    expect(parseHex(" c81e28 ")).toEqual([200, 30, 40]);
    expect(parseHex("#fa0")).toEqual([255, 170, 0]);
    expect(parseHex("#12")).toBeNull();
    expect(parseHex("zzzzzz")).toBeNull();
  });

  it("recolours pixel and region checks, inverted ones too", () => {
    const region = { region: { rect: { x: 0, y: 0, width: 1, height: 1 }, rgb: [1, 2, 3] as [number, number, number], tolerance: 5, minPixels: 9 } };
    expect(withColor(region, [9, 9, 9])).toEqual({ region: { ...region.region, rgb: [9, 9, 9] } });
    expect(withColor({ not: region }, [9, 9, 9])).toEqual({ not: { region: { ...region.region, rgb: [9, 9, 9] } } });
    const pixel = { pixel: { point: { x: 0.5, y: 0.5 }, rgb: [1, 2, 3] as [number, number, number], tolerance: 0 } };
    expect(withColor(pixel, [4, 5, 6])).toEqual({ pixel: { ...pixel.pixel, rgb: [4, 5, 6] } });
    expect(withColor({ screen: { id: "s" } }, [4, 5, 6])).toEqual({ screen: { id: "s" } });
  });
});

describe("reshapeRect", () => {
  const r = { x: 10, y: 10, width: 20, height: 20 };
  it("moves inside the window", () => {
    expect(reshapeRect(r, "move", 5, -3, 100, 100)).toEqual({ x: 15, y: 7, width: 20, height: 20 });
    expect(reshapeRect(r, "move", 500, -50, 100, 100)).toEqual({ x: 80, y: 0, width: 20, height: 20 });
  });
  it("resizes from each corner, at least 4x4 and inside the window", () => {
    expect(reshapeRect(r, "se", 10, 5, 100, 100)).toEqual({ x: 10, y: 10, width: 30, height: 25 });
    expect(reshapeRect(r, "nw", -5, -5, 100, 100)).toEqual({ x: 5, y: 5, width: 25, height: 25 });
    expect(reshapeRect(r, "ne", -100, 100, 100, 100)).toEqual({ x: 10, y: 26, width: 4, height: 4 });
    expect(reshapeRect(r, "sw", -50, 500, 100, 100)).toEqual({ x: 0, y: 10, width: 30, height: 90 });
  });
});

describe("click where found: which condition", () => {
  const RED: RGB = [255, 0, 0];
  const BLUE: RGB = [0, 0, 255];
  // Red at (2,2) inside the region; blue at (7,7) for the pixel check.
  const frame = paint(paint(frameOf([0, 0, 0]), 2, 2, RED), 7, 7, BLUE);
  const region: Check = { region: { rect: { x: 0, y: 0, width: 0.5, height: 0.5 }, rgb: RED, tolerance: 0, minPixels: 1 } };
  const two = (from?: string) =>
    rule("r", { all: withIds([region, pixel(at(7, 7), BLUE)]) }, {
      do: { click: { target: { found: { offset: { x: 0, y: 0 }, ...(from ? { from } : {}) } } } },
    });
  const target = (r: Rule) => evaluateRule(frame, r, profileWith([r])).target;

  it("defaults to the first region, as old profiles expect", () => {
    expect(target(two())).toEqual(at(2, 2));
    expect(clickIndex(two())).toBe(0);
  });

  it("clicks the chosen pixel or region, and falls back when it is gone", () => {
    expect(target(two("c-2"))).toEqual(at(7, 7));
    expect(clickIndex(two("c-2"))).toBe(1);
    expect(target(two("c-1"))).toEqual(at(2, 2));
    expect(target(two("gone"))).toEqual(at(2, 2));
  });

  it("follows the check by id when the list is reordered", () => {
    const r = two("c-2");
    const swapped = { ...r, when: { all: [...checkItems(r.when)].reverse() } };
    expect(clickIndex(swapped)).toBe(0);
    expect(target(swapped)).toEqual(at(7, 7));
  });

  it("clickFrom names old checks with ids and keeps the offset", () => {
    const old = rule("r", { all: [region, pixel(at(7, 7), BLUE)] }, {
      do: { click: { target: { found: { offset: { x: 0.1, y: 0 } } } } },
    });
    const next = clickFrom(old, 1);
    expect(next.do.click.target).toEqual({ found: { offset: { x: 0.1, y: 0 }, from: "c-2" } });
    expect(checkItems(next.when).map((c) => ("pixel" in c ? c.pixel.id : "region" in c ? c.region.id : null))).toEqual(["c-1", "c-2"]);
  });
});

it("searches templates in reading order, including the bottom right and tolerance boundary", () => {
  const profile = starterProfile({ title: "Icons" });
  const template = { width: 2, height: 1, tolerance: 1, rgb: [30,240,90,255,200,22] };
  const rule = clickFrom({ ...newRule(profile), when: { all: [{ template }] } }, 0);
  const frame = frameOf([0,0,0]);
  paint(frame, 8, 9, [30,240,90]);
  paint(frame, 9, 9, [255,200,23]);
  expect(evaluateRule(frame, rule, profile).target).toEqual({ x: 0.9, y: 0.95 });
  expect(evaluate(frame, { template: { ...template, tolerance: 0 } }, profile).passed).toBe(false);
  const moved = { ...frame, data: frame.data.slice() };
  paint(moved, 0, 0, [30,240,90]);
  paint(moved, 1, 0, [255,200,23]);
  expect(evaluateRule(moved, rule, profile).target).toEqual({ x: 0.1, y: 0.05 });
  expect(explainRule(frameOf([0,0,0]), rule, profile)).toContain("image not found");
});

it("matches a 1024 px template on either axis and rejects 1025 px", () => {
  const profile = starterProfile({ title: "Large buttons" });
  for (const [width, height] of [[1024, 4], [4, 1024], [1025, 4], [4, 1025]]) {
    const data = new Uint8ClampedArray(width * height * 4).fill(255);
    const template = { width, height, rgb: Array(width * height * 3).fill(255), tolerance: 0 };
    const result = evaluate({ width, height, data }, { template }, profile);
    expect(result.passed).toBe(Math.max(width, height) === 1024);
    if (result.passed) expect(result.found).toEqual({ x: 0.5, y: 0.5 });
  }
});
