// The rule file format, mirrored from crates/rules (Rust). Coordinates are
// fractions (0–1) of the game window; the editor shows window points.

export type RGB = [number, number, number];
export interface Pt { x: number; y: number }
export interface Rect { x: number; y: number; width: number; height: number }

// `id` names a pixel or region check so "Click where found" can point at it.
export type PixelCheck = { pixel: { point: Pt; rgb: RGB; tolerance: number; id?: string } };
export type RegionCheck = { region: { rect: Rect; rgb: RGB; tolerance: number; minPixels: number; id?: string } };
export type ScreenCheck = { screen: { id: string } };
export const MAX_TEMPLATE_SIDE = 1024;
export type Template = { width: number; height: number; rgb: number[]; tolerance: number; id?: string };
export type Check =
  | { template: Template }
  | PixelCheck
  | RegionCheck
  | ScreenCheck
  | { all: Check[] }
  | { any: Check[] }
  | { not: Check };

/** `found.from` is the id of the check whose position is clicked; unset means the first region. */
export type Target = { fixed: Pt } | { found: { offset: Pt; from?: string } };
export type After = "nothing" | { wait: { ms: number } } | { waitUntil: { check: Check; timeoutMs: number } };

export interface Rule {
  id: string;
  name: string;
  enabled: boolean;
  screen: string | null;
  when: Check;
  do: { click: { target: Target } };
  then: After;
  cooldownMs: number;
}

export interface Screen { id: string; name: string; check: Check }

export interface RuleProfile {
  name: string;
  referenceSize: [number, number];
  screens: Screen[];
  rules: Rule[];
}

/** What a profile's Rules tab starts from (and Reset restores): an empty rule file. */
export const starterProfile = (p: { title: string }): RuleProfile => ({
  name: p.title,
  referenceSize: [390, 690],
  screens: [],
  rules: [],
});

/* ---------- frames ---------- */

export interface Frame { width: number; height: number; data: Uint8ClampedArray }

export function colorAt(frame: Frame, pt: Pt): RGB | null {
  if (!(pt.x >= 0 && pt.x < 1 && pt.y >= 0 && pt.y < 1)) return null;
  const x = Math.floor(pt.x * frame.width);
  const y = Math.floor(pt.y * frame.height);
  const i = (y * frame.width + x) * 4;
  return [frame.data[i], frame.data[i + 1], frame.data[i + 2]];
}

/** Largest per-channel difference, the same measure as the Rust engine. */
export const colorDiff = (a: RGB, b: RGB) => Math.max(...a.map((v, i) => Math.abs(v - b[i])));

export const hex = (rgb: RGB) =>
  "#" + rgb.map((v) => v.toString(16).padStart(2, "0").toUpperCase()).join("");

/* ---------- evaluation (mirrors crates/rules/src/eval.rs) ---------- */

export interface Outcome {
  passed: boolean;
  found?: Pt;
  actual?: RGB;
  diff?: number;
  count?: number;
}

// Snapshot frames and editor checks are immutable. Reuse a scan across the
// markers, verdicts, and target lookup, including while moving the pointer.
const scans = new WeakMap<Frame, WeakMap<Template, Outcome>>();
function search(frame: Frame, t: Template): Outcome {
  const { width: w, height: h, rgb, tolerance } = t;
  if (!(w > 0 && h > 0 && w <= MAX_TEMPLATE_SIDE && h <= MAX_TEMPLATE_SIDE && rgb.length === w*h*3)) return { passed: false };
  const { data, width, height } = frame;
  let anchor = 0, contrast = 0;
  for (let i = 0; i < w*h; i++) {
    for (let c = 0; c < 3; c++) {
      const delta = Math.abs(rgb[3*i+c] - rgb[c]);
      if (delta > contrast) { contrast = delta; anchor = i; }
    }
  }
  for (let y = 0; y <= height-h; y++) {
    candidate: for (let x = 0; x <= width-w; x++) {
      for (let j = -1; j < w*h; j++) {
        const i = j < 0 ? anchor : j;
        const p = ((y + Math.floor(i/w))*width + x + i%w)*4;
        if (!data[p+3]) continue candidate;
        for (let c = 0; c < 3; c++) {
          if (Math.abs(data[p+c] - rgb[3*i+c]) > tolerance) continue candidate;
        }
      }
      return { passed: true, found: { x: (x+w/2)/width, y: (y+h/2)/height } };
    }
  }
  return { passed: false };
}

export function evaluate(frame: Frame, check: Check, profile: RuleProfile, depth = 0): Outcome {
  if (depth > 16) return { passed: false };
  if ("template" in check) {
    const cache = scans.get(frame) ?? new WeakMap<Template, Outcome>();
    scans.set(frame, cache);
    const outcome = cache.get(check.template) ?? search(frame, check.template);
    cache.set(check.template, outcome);
    return outcome;
  }
  if ("pixel" in check) {
    const { point, rgb, tolerance } = check.pixel;
    const actual = colorAt(frame, point);
    if (!actual) return { passed: false };
    const diff = colorDiff(actual, rgb);
    return { passed: diff <= tolerance, actual, diff };
  }
  if ("region" in check) {
    const { rect, rgb, tolerance, minPixels } = check.region;
    const left = Math.floor(rect.x * frame.width);
    const top = Math.floor(rect.y * frame.height);
    const right = Math.min(frame.width, Math.ceil((rect.x + rect.width) * frame.width));
    const bottom = Math.min(frame.height, Math.ceil((rect.y + rect.height) * frame.height));
    const rw = Math.max(0, right - left), rh = Math.max(0, bottom - top);
    const mask = new Uint8Array(rw * rh);
    let count = 0;
    for (let y = top; y < bottom; y++) {
      for (let x = left; x < right; x++) {
        const i = (y * frame.width + x) * 4;
        const d = Math.max(
          Math.abs(frame.data[i] - rgb[0]),
          Math.abs(frame.data[i + 1] - rgb[1]),
          Math.abs(frame.data[i + 2] - rgb[2]),
        );
        if (d <= tolerance) { count++; mask[(y - top) * rw + (x - left)] = 1; }
      }
    }
    if (count === 0 || count < Math.max(1, minPixels)) return { passed: false, count };
    const [ax, ay] = aim(mask, rw, rh)!;
    return {
      passed: true,
      count,
      found: { x: (left + ax + 0.5) / frame.width, y: (top + ay + 0.5) / frame.height },
    };
  }
  if ("screen" in check) {
    const screen = profile.screens.find((s) => s.id === check.screen.id);
    return { passed: !!screen && evaluate(frame, screen.check, profile, depth + 1).passed };
  }
  if ("all" in check) {
    let found: Pt | undefined;
    for (const c of check.all) {
      const o = evaluate(frame, c, profile, depth + 1);
      if (!o.passed) return { passed: false };
      found ??= o.found;
    }
    return { passed: true, found };
  }
  if ("any" in check) {
    for (const c of check.any) {
      const o = evaluate(frame, c, profile, depth + 1);
      if (o.passed) return o;
    }
    return { passed: false };
  }
  return { passed: !evaluate(frame, check.not, profile, depth + 1).passed };
}

/**
 * Where to click among the matches of a w×h area (row-major mask): in the
 * biggest touching patch, the matching pixel nearest that patch's centre, so
 * the click always lands on the colour. Ties go to what comes first reading
 * top to bottom. Mirrors `aim` in crates/rules/src/eval.rs.
 */
export function aim(mask: ArrayLike<number>, w: number, h: number): [number, number] | null {
  const label = new Uint32Array(mask.length);
  let best: number[] | null = null;
  let next = 0;
  for (let start = 0; start < mask.length; start++) {
    if (!mask[start] || label[start]) continue;
    label[start] = ++next;
    const stack = [start];
    const patch: number[] = [];
    while (stack.length) {
      const i = stack.pop()!;
      patch.push(i);
      const x = i % w, y = (i / w) | 0;
      for (let dy = -1; dy <= 1; dy++) {
        for (let dx = -1; dx <= 1; dx++) {
          const nx = x + dx, ny = y + dy;
          if ((!dx && !dy) || nx < 0 || ny < 0 || nx >= w || ny >= h) continue;
          const j = ny * w + nx;
          if (mask[j] && !label[j]) { label[j] = next; stack.push(j); }
        }
      }
    }
    if (!best || patch.length > best.length) best = patch;
  }
  if (!best) return null;
  best.sort((a, b) => a - b);
  let cx = 0, cy = 0;
  for (const i of best) { cx += i % w; cy += (i / w) | 0; }
  cx /= best.length; cy /= best.length;
  let pick = best[0], pickD = Infinity;
  for (const i of best) {
    const d = (i % w - cx) ** 2 + (((i / w) | 0) - cy) ** 2;
    if (d < pickD) { pickD = d; pick = i; }
  }
  return [pick % w, (pick / w) | 0];
}

export interface RuleResult {
  /** Why the rule does or does not fire on this frame. */
  status: "disabled" | "off-screen" | "no-match" | "no-target" | "match";
  target?: Pt;
  found?: Pt;
}

export function evaluateRule(frame: Frame, rule: Rule, profile: RuleProfile): RuleResult {
  if (!rule.enabled) return { status: "disabled" };
  if (rule.screen && !evaluate(frame, { screen: { id: rule.screen } }, profile).passed) {
    return { status: "off-screen" };
  }
  if (checkItems(rule.when).length === 0) return { status: "no-match" };
  const outcome = evaluate(frame, rule.when, profile);
  if (!outcome.passed) return { status: "no-match" };
  const t = rule.do.click.target;
  const source = clickSource(rule);
  const found = source ? position(frame, source, profile) : outcome.found;
  const target =
    "fixed" in t ? t.fixed : found && { x: found.x + t.found.offset.x, y: found.y + t.found.offset.y };
  if (!target || !(target.x >= 0 && target.x < 1 && target.y >= 0 && target.y < 1)) {
    return { status: "no-target", found };
  }
  return { status: "match", target, found };
}

/** Where a pixel or region check would be clicked, if it passes (mirrors FrameEvaluator::position). */
export function position(frame: Frame, check: Check, profile: RuleProfile): Pt | undefined {
  if ("pixel" in check) return evaluate(frame, check, profile).passed ? check.pixel.point : undefined;
  if ("template" in check || "region" in check) return evaluate(frame, check, profile).found;
  return undefined;
}

/** The id of a pixel or region check (not an inverted one), the kinds "Click where found" can use. */
export function positionalId(check: Check): string | undefined {
  if ("pixel" in check) return check.pixel.id;
  if ("template" in check) return check.template.id;
  if ("region" in check) return check.region.id;
  return undefined;
}

const isPositional = (c: Check) => "pixel" in c || "region" in c || "template" in c;

/** The check a "Click where found" rule clicks when `from` names one (mirrors Rule::click_source). */
export function clickSource(rule: Rule): Check | undefined {
  const t = rule.do.click.target;
  if (!("found" in t) || !t.found.from) return undefined;
  const from = t.found.from;
  const search = (c: Check): Check | undefined =>
    isPositional(c) && positionalId(c) === from
      ? c
      : "all" in c
        ? c.all.map(search).find(Boolean)
        : "any" in c
          ? c.any.map(search).find(Boolean)
          : undefined;
  return search(rule.when);
}

/** Which of a rule's listed checks "Click where found" clicks: the chosen one, else the first region. */
export function clickIndex(rule: Rule): number | null {
  const t = rule.do.click.target;
  if (!("found" in t)) return null;
  const items = checkItems(rule.when);
  const source = clickSource(rule);
  const i = source ? items.indexOf(source) : items.findIndex((c) => "region" in c || "template" in c);
  return i >= 0 ? i : null;
}

/** The listed checks "Click where found" can use, by index: pixels and regions that are not inverted. */
export const clickChoices = (items: Check[]): number[] =>
  items.flatMap((c, i) => (isPositional(c) ? [i] : []));

/** Gives every pixel and region check an id ("c-1", "c-2", …), keeping ids it already has. */
export function withIds(items: Check[]): Check[] {
  const taken = items.map(positionalId).filter((id): id is string => !!id);
  return items.map((c) => {
    if (!isPositional(c) || positionalId(c)) return c;
    const id = uid("c", taken);
    taken.push(id);
    if ("template" in c) return { template: { ...c.template, id } };
    return "pixel" in c ? { pixel: { ...c.pixel, id } } : { region: { ...(c as RegionCheck).region, id } };
  });
}

/** `rule` clicking where listed check `i` is found, naming that check by a stable id. */
export function clickFrom(rule: Rule, i: number): Rule {
  const items = withIds(checkItems(rule.when));
  const t = rule.do.click.target;
  const offset = "found" in t ? t.found.offset : { x: 0, y: 0 };
  return { ...rule, when: { all: items }, do: { click: { target: { found: { offset, from: positionalId(items[i]) } } } } };
}

/** Colour differences at or below this look like the same colour drifting between frames. */
const NEAR = 40;

/** Why one check fails on this frame, in plain words, or null if it passes. */
export function explainCheck(frame: Frame, check: Check, profile: RuleProfile): string | null {
  const outcome = evaluate(frame, check, profile);
  if (outcome.passed) return null;
  const inverted = "not" in check;
  const base = inverted ? check.not : check;
  const inner = inverted ? evaluate(frame, base, profile) : outcome;
  if ("template" in base) return inverted ? "image is present" : "image not found at the captured size";
  if ("pixel" in base) {
    const tol = base.pixel.tolerance;
    if (inverted) return `colour is present (off by ${inner.diff}, within ±${tol}), but this check wants it absent`;
    if (!inner.actual) return "the point is outside the window";
    const d = inner.diff ?? 0;
    return d <= NEAR
      ? `colour is off by ${d}, tolerance is only ±${tol}`
      : `a different colour is here (off by ${d}, tolerance ±${tol})`;
  }
  if ("region" in base) {
    const { tolerance, minPixels } = base.region;
    if (inverted) return `the colour is present (${inner.count ?? 0} px)`;
    return `found ${inner.count ?? 0} px within ±${tolerance}, needs ${minPixels}`;
  }
  if ("screen" in base) {
    const name = profile.screens.find((s) => s.id === base.screen.id)?.name ?? base.screen.id;
    return inverted ? `screen "${name}" is showing` : `screen "${name}" is not showing`;
  }
  return "group check does not match";
}

/** A one-click fix for a pixel check that is only slightly off: the tolerance it needs. */
export function toleranceFix(frame: Frame, check: Check): number | null {
  if ("not" in check || !("pixel" in check)) return null;
  const actual = colorAt(frame, check.pixel.point);
  if (!actual) return null;
  const d = colorDiff(actual, check.pixel.rgb);
  return d > check.pixel.tolerance && d <= NEAR ? d : null;
}

/** Short reason a rule does not fire on this frame, naming the first failing check. */
export function explainRule(frame: Frame, rule: Rule, profile: RuleProfile): string {
  const res = evaluateRule(frame, rule, profile);
  switch (res.status) {
    case "match":
      return "matches";
    case "disabled":
      return "rule is off";
    case "off-screen": {
      const name = profile.screens.find((s) => s.id === rule.screen)?.name ?? rule.screen;
      return `screen "${name}" is not showing`;
    }
    case "no-target":
      return res.found || "fixed" in rule.do.click.target
        ? "matched, but the click point is outside the window"
        : "matched, but there is no found position to click: choose a condition under Do";
    case "no-match": {
      const items = checkItems(rule.when);
      if (!items.length) return "no checks yet";
      for (let i = 0; i < items.length; i++) {
        const why = explainCheck(frame, items[i], profile);
        if (why) return `check ${i + 1}: ${why}`;
      }
      return "checks do not match";
    }
  }
}

/** The rule the engine would click on this frame: the first match, top down. */
export function enginePick(frame: Frame, profile: RuleProfile): string | null {
  return profile.rules.find((r) => evaluateRule(frame, r, profile).status === "match")?.id ?? null;
}

/** One row of a rule's "Test on every snapshot" list. */
export function ruleVerdict(frame: Frame, rule: Rule, profile: RuleProfile): { ok: boolean; text: string } {
  const r = evaluateRule(frame, rule, profile);
  const win = enginePick(frame, profile) === rule.id;
  return {
    ok: r.status === "match",
    text: win ? "clicks" : r.status === "match" ? "matches, a rule above wins" : explainRule(frame, rule, profile),
  };
}

/** One row of a screen's "Test on every snapshot" list. An empty screen never shows. */
export function screenVerdict(frame: Frame, screen: Screen, profile: RuleProfile): { ok: boolean; text: string } {
  const ok = checkItems(screen.check).length > 0 && evaluate(frame, screen.check, profile).passed;
  return { ok, text: ok ? "showing" : "not showing" };
}

/* ---------- editing helpers ---------- */

/** The editor shows a rule's `when` as a flat "all of" list. */
export const checkItems = (check: Check): Check[] => ("all" in check ? check.all : [check]);

export const uid = (prefix: string, taken: string[]) => {
  for (let i = 1; ; i++) {
    const id = `${prefix}-${i}`;
    if (!taken.includes(id)) return id;
  }
};

export const round4 = (v: number) => Math.round(v * 10000) / 10000;

/** What a new rule does after it clicks, and what picking "Wait" starts from. */
export const DEFAULT_WAIT_MS = 100;

export function newRule(profile: RuleProfile): Rule {
  return {
    id: uid("rule", profile.rules.map((r) => r.id)),
    name: "New rule",
    enabled: true,
    screen: null,
    when: { all: [] },
    do: { click: { target: { fixed: { x: 0.5, y: 0.5 } } } },
    then: { wait: { ms: DEFAULT_WAIT_MS } },
    cooldownMs: 0,
  };
}

/** "#383941", "383941" or "#abc" → RGB; null when it is not a colour. */
export function parseHex(text: string): RGB | null {
  let s = text.trim().replace(/^#/, "");
  if (/^[0-9a-f]{3}$/i.test(s)) s = s.split("").map((c) => c + c).join("");
  if (!/^[0-9a-f]{6}$/i.test(s)) return null;
  return [0, 2, 4].map((i) => parseInt(s.slice(i, i + 2), 16)) as RGB;
}

/** The same pixel or region check (inverted or not) searching for another colour. */
export function withColor(check: Check, rgb: RGB): Check {
  if ("not" in check) return { not: withColor(check.not, rgb) };
  if ("pixel" in check) return { pixel: { ...check.pixel, rgb } };
  if ("region" in check) return { region: { ...check.region, rgb } };
  return check;
}

/** The same region check (inverted or not) searching another area. */
export function withRect(check: Check, rect: Rect): Check {
  if ("not" in check) return { not: withRect(check.not, rect) };
  if ("region" in check) return { region: { ...check.region, rect } };
  return check;
}

export type Handle = "move" | "nw" | "ne" | "sw" | "se";

/**
 * A rectangle (in whole pixels) after dragging its body or a corner by
 * (dx, dy), kept inside a w×h window and at least 4×4.
 */
export function reshapeRect(r: Rect, handle: Handle, dx: number, dy: number, w: number, h: number): Rect {
  const MIN = 4;
  if (handle === "move") {
    const x = Math.min(Math.max(0, r.x + dx), w - r.width);
    const y = Math.min(Math.max(0, r.y + dy), h - r.height);
    return { x, y, width: r.width, height: r.height };
  }
  let x0 = r.x, y0 = r.y, x1 = r.x + r.width, y1 = r.y + r.height;
  if (handle === "nw" || handle === "sw") x0 = Math.min(Math.max(0, x0 + dx), x1 - MIN);
  if (handle === "ne" || handle === "se") x1 = Math.max(Math.min(w, x1 + dx), x0 + MIN);
  if (handle === "nw" || handle === "ne") y0 = Math.min(Math.max(0, y0 + dy), y1 - MIN);
  if (handle === "sw" || handle === "se") y1 = Math.max(Math.min(h, y1 + dy), y0 + MIN);
  return { x: x0, y: y0, width: x1 - x0, height: y1 - y0 };
}
