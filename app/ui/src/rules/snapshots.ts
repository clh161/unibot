// Sample game screenshots for the prototype. They are drawn in code so the
// editor can be tried in a browser without a game; capturing real frames from
// the game window comes when the editor is wired to the Rust engine.
import type { Frame } from "./model";

export const SNAP_W = 390;
export const SNAP_H = 690;

export interface Snapshot {
  id: string;
  name: string;
  /** Pixels, possibly at Retina resolution. */
  frame: Frame;
  url: string;
  /** Window size in points: the X/Y the editor shows. */
  width: number;
  height: number;
  /** Captured from the game window (can be deleted), not a drawn sample. */
  captured?: boolean;
}

type Ctx = CanvasRenderingContext2D;

function city(ctx: Ctx, notification: boolean) {
  const sky = ctx.createLinearGradient(0, 0, 0, SNAP_H);
  sky.addColorStop(0, "#1c2b4a");
  sky.addColorStop(1, "#2f4a3a");
  ctx.fillStyle = sky;
  ctx.fillRect(0, 0, SNAP_W, SNAP_H);
  // top bar: coins and gems
  ctx.fillStyle = "#101826";
  ctx.fillRect(0, 0, SNAP_W, 54);
  ctx.fillStyle = "#ffd23f";
  ctx.beginPath(); ctx.arc(28, 27, 11, 0, 7); ctx.fill();
  ctx.fillStyle = "#e6edf7";
  ctx.font = "600 15px -apple-system, system-ui, sans-serif";
  ctx.fillText("12,480", 46, 32);
  ctx.fillStyle = "#b46cff";
  ctx.beginPath(); ctx.moveTo(250, 16); ctx.lineTo(262, 27); ctx.lineTo(250, 38); ctx.lineTo(238, 27); ctx.fill();
  ctx.fillStyle = "#e6edf7";
  ctx.fillText("356", 270, 32);
  // buildings
  const houses: [number, number, number, number, string][] = [
    [30, 250, 90, 120, "#7a4b32"], [150, 200, 100, 170, "#5c6f8a"], [270, 270, 90, 100, "#8a5a44"],
    [60, 420, 120, 110, "#6b5a7a"], [220, 400, 120, 130, "#4f7a63"],
  ];
  for (const [x, y, w, h, c] of houses) {
    ctx.fillStyle = c; ctx.fillRect(x, y, w, h);
    ctx.fillStyle = "#3a2a24";
    ctx.beginPath(); ctx.moveTo(x - 8, y); ctx.lineTo(x + w / 2, y - 40); ctx.lineTo(x + w + 8, y); ctx.fill();
    ctx.fillStyle = "#f5d98b";
    ctx.fillRect(x + 14, y + 20, 18, 18); ctx.fillRect(x + w - 32, y + 20, 18, 18);
  }
  // bottom navigation: City tab highlighted
  ctx.fillStyle = "#141c2b";
  ctx.fillRect(0, 630, SNAP_W, 60);
  ctx.fillStyle = "rgb(200,84,15)";
  roundRect(ctx, 22, 640, 78, 44, 10);
  ctx.fillStyle = "#2a3550";
  roundRect(ctx, 115, 640, 78, 44, 10);
  roundRect(ctx, 208, 640, 78, 44, 10);
  ctx.fillStyle = "rgb(208,22,5)";
  roundRect(ctx, 296, 640, 78, 44, 10);
  ctx.fillStyle = "#e6edf7";
  ctx.font = "600 12px -apple-system, system-ui, sans-serif";
  ctx.fillText("City", 48, 674);
  ctx.fillText("Shop", 138, 674);
  ctx.fillText("Guild", 231, 674);
  ctx.fillText("Goals", 319, 674);
  if (notification) {
    ctx.fillStyle = "rgb(239,49,19)";
    ctx.beginPath(); ctx.arc(316, 642, 8, 0, 7); ctx.fill();
  }
}

function dim(ctx: Ctx) {
  ctx.fillStyle = "rgba(0,0,0,0.55)";
  ctx.fillRect(0, 0, SNAP_W, SNAP_H);
}

function bounty(ctx: Ctx) {
  city(ctx, true);
  dim(ctx);
  ctx.fillStyle = "rgb(245,237,220)";
  roundRect(ctx, 40, 180, 310, 340, 18);
  ctx.fillStyle = "rgb(255,241,139)";
  star(ctx, 84, 214, 16);
  ctx.fillStyle = "#3b2a1a";
  ctx.font = "700 18px -apple-system, system-ui, sans-serif";
  ctx.fillText("Bounty complete!", 108, 221);
  ctx.font = "14px -apple-system, system-ui, sans-serif";
  ctx.fillStyle = "#6b5a48";
  ctx.fillText("Reward: 1,200 coins, 5 gems", 80, 300);
  ctx.fillStyle = "#ffd23f";
  ctx.beginPath(); ctx.arc(195, 370, 34, 0, 7); ctx.fill();
  ctx.fillStyle = "rgb(29,244,87)";
  roundRect(ctx, 115, 448, 160, 44, 12);
  ctx.fillStyle = "#0b3d1a";
  ctx.font = "700 16px -apple-system, system-ui, sans-serif";
  ctx.fillText("Collect", 166, 476);
}

function market(ctx: Ctx, saleReady: boolean) {
  city(ctx, false);
  dim(ctx);
  ctx.fillStyle = "rgb(245,237,220)";
  roundRect(ctx, 30, 178, 330, 380, 16);
  ctx.fillStyle = "rgb(254,220,78)";
  roundRect(ctx, 30, 178, 330, 38, 16);
  ctx.fillStyle = "#3b2a1a";
  ctx.font = "700 16px -apple-system, system-ui, sans-serif";
  ctx.fillText("Market", 90, 203);
  ctx.fillStyle = "rgb(254,220,78)";
  ctx.beginPath(); ctx.arc(70, 196, 9, 0, 7); ctx.fill();
  ctx.fillStyle = "rgb(255,69,29)";
  ctx.beginPath(); ctx.arc(332, 196, 13, 0, 7); ctx.fill();
  ctx.strokeStyle = "#fff"; ctx.lineWidth = 3;
  ctx.beginPath(); ctx.moveTo(326, 190); ctx.lineTo(338, 202); ctx.moveTo(338, 190); ctx.lineTo(326, 202); ctx.stroke();
  const items = ["Iron sword", "Wooden shield", "Herb potion", "Silk cloak"];
  items.forEach((name, i) => {
    const y = 250 + i * 72;
    ctx.fillStyle = "#e7dcc6";
    roundRect(ctx, 46, y, 298, 60, 10);
    ctx.fillStyle = ["#9aa5b1", "#a0703c", "#5fbf6a", "#7a62c9"][i];
    roundRect(ctx, 56, y + 10, 40, 40, 8);
    ctx.fillStyle = "#3b2a1a";
    ctx.font = "600 14px -apple-system, system-ui, sans-serif";
    ctx.fillText(name, 108, y + 26);
    ctx.fillStyle = "#7a6a58";
    ctx.font = "12px -apple-system, system-ui, sans-serif";
    const sold = saleReady && i === 2;
    ctx.fillText(sold ? "Sold · 340 coins" : "Listed · 2h left", 108, y + 44);
    if (sold) {
      ctx.fillStyle = "rgb(33,246,93)";
      roundRect(ctx, 254, y + 14, 78, 32, 9);
      ctx.fillStyle = "#0b3d1a";
      ctx.font = "700 13px -apple-system, system-ui, sans-serif";
      ctx.fillText("Collect", 270, y + 35);
    }
  });
}

function roundRect(ctx: Ctx, x: number, y: number, w: number, h: number, r: number) {
  ctx.beginPath();
  ctx.moveTo(x + r, y);
  ctx.arcTo(x + w, y, x + w, y + h, r);
  ctx.arcTo(x + w, y + h, x, y + h, r);
  ctx.arcTo(x, y + h, x, y, r);
  ctx.arcTo(x, y, x + w, y, r);
  ctx.fill();
}

function star(ctx: Ctx, cx: number, cy: number, r: number) {
  ctx.beginPath();
  for (let i = 0; i < 10; i++) {
    const a = -Math.PI / 2 + (i * Math.PI) / 5;
    const rr = i % 2 ? r * 0.45 : r;
    ctx.lineTo(cx + rr * Math.cos(a), cy + rr * Math.sin(a));
  }
  ctx.fill();
}

/** Small, fixed sensor noise so colours are close but not exact, like a real capture. */
function addNoise(img: ImageData, seed: number) {
  let s = seed;
  for (let i = 0; i < img.data.length; i += 4) {
    for (let c = 0; c < 3; c++) {
      s = (s * 1103515245 + 12345) & 0x7fffffff;
      img.data[i + c] = Math.max(0, Math.min(255, img.data[i + c] + ((s >> 16) % 7) - 3));
    }
  }
}

function render(id: string, name: string, seed: number, draw: (ctx: Ctx) => void): Snapshot {
  const canvas = document.createElement("canvas");
  canvas.width = SNAP_W;
  canvas.height = SNAP_H;
  const ctx = canvas.getContext("2d", { willReadFrequently: true })!;
  draw(ctx);
  const img = ctx.getImageData(0, 0, SNAP_W, SNAP_H);
  addNoise(img, seed);
  ctx.putImageData(img, 0, 0);
  return { id, name, frame: { width: SNAP_W, height: SNAP_H, data: img.data }, url: canvas.toDataURL(), width: SNAP_W, height: SNAP_H };
}

/** Decode a captured PNG into pixels the editor can test rules against. */
export async function decodeSnapshot(info: { id: string; name: string; width: number; height: number; url: string }): Promise<Snapshot> {
  const img = new Image();
  img.src = info.url;
  await img.decode();
  const canvas = document.createElement("canvas");
  canvas.width = img.naturalWidth;
  canvas.height = img.naturalHeight;
  const ctx = canvas.getContext("2d", { willReadFrequently: true })!;
  ctx.drawImage(img, 0, 0);
  const data = ctx.getImageData(0, 0, canvas.width, canvas.height).data;
  return { ...info, frame: { width: canvas.width, height: canvas.height, data }, captured: true };
}

/** Shown until the first capture: a plain frame, so the editor still works. */
export function blankSnapshot(): Snapshot {
  const canvas = document.createElement("canvas");
  canvas.width = SNAP_W;
  canvas.height = SNAP_H;
  const ctx = canvas.getContext("2d")!;
  ctx.fillStyle = "#1b2130";
  ctx.fillRect(0, 0, SNAP_W, SNAP_H);
  ctx.fillStyle = "#8b95a7";
  ctx.font = "600 16px system-ui, sans-serif";
  ctx.textAlign = "center";
  ctx.fillText("No snapshot yet", SNAP_W / 2, SNAP_H / 2 - 10);
  ctx.font = "13px system-ui, sans-serif";
  ctx.fillText("Press Capture to grab the game window", SNAP_W / 2, SNAP_H / 2 + 14);
  const img = ctx.getImageData(0, 0, SNAP_W, SNAP_H);
  return { id: "blank", name: "No snapshot", frame: { width: SNAP_W, height: SNAP_H, data: img.data }, url: canvas.toDataURL(), width: SNAP_W, height: SNAP_H };
}

let cache: Snapshot[] | null = null;

export function sampleSnapshots(): Snapshot[] {
  cache ??= [
    render("city", "City", 7, (c) => city(c, true)),
    render("bounty", "Bounty popup", 11, bounty),
    render("market-sale", "Market · sale ready", 13, (c) => market(c, true)),
    render("market-empty", "Market · nothing sold", 17, (c) => market(c, false)),
  ];
  return cache;
}
