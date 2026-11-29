/**
 * 截图的几何：坐标与矩形这些原语，加上选区八个控制点的位置、命中判定、拖动结果。
 *
 * 全是纯函数、**不依赖任何别的模块**——所以能直接跑测试
 * （`node --test src/shot/geometry.test.ts`）。这类边界算术
 * （拖左边把右边越过去了会怎样、贴着屏幕边缘怎么夹）正是靠肉眼最容易放过的地方。
 *
 * 原语放这儿而不是 shapes.ts，是为了让这个模块零依赖；shapes.ts 原样再导出，
 * 别处 `from "./shapes"` 的写法都不用改。
 */

/** 显示器逻辑坐标（点） */
export interface Pt {
  x: number;
  y: number;
}

export interface Rect {
  x: number;
  y: number;
  w: number;
  h: number;
}

/** 两点规整成矩形：拖反了也不会得到负的宽高 */
export function normRect(a: Pt, b: Pt): Rect {
  return { x: Math.min(a.x, b.x), y: Math.min(a.y, b.y), w: Math.abs(a.x - b.x), h: Math.abs(a.y - b.y) };
}

/** 八个控制点，从左上角顺时针 */
export type Handle = "nw" | "n" | "ne" | "e" | "se" | "s" | "sw" | "w";

export const HANDLES: Handle[] = ["nw", "n", "ne", "e", "se", "s", "sw", "w"];

/** 点中控制点的容差（逻辑像素）：比视觉上的圆点大一圈，不然很难拽住 */
export const GRAB = 6;

/** 各控制点对应的鼠标指针 */
export const HANDLE_CURSOR: Record<Handle, string> = {
  nw: "nwse-resize",
  se: "nwse-resize",
  ne: "nesw-resize",
  sw: "nesw-resize",
  n: "ns-resize",
  s: "ns-resize",
  e: "ew-resize",
  w: "ew-resize",
};

/** 八个控制点的坐标 */
export function handlePoints(r: Rect): Record<Handle, Pt> {
  const [x0, y0, x1, y1] = [r.x, r.y, r.x + r.w, r.y + r.h];
  const [cx, cy] = [r.x + r.w / 2, r.y + r.h / 2];
  return {
    nw: { x: x0, y: y0 },
    n: { x: cx, y: y0 },
    ne: { x: x1, y: y0 },
    e: { x: x1, y: cy },
    se: { x: x1, y: y1 },
    s: { x: cx, y: y1 },
    sw: { x: x0, y: y1 },
    w: { x: x0, y: cy },
  };
}

/** 这个点落在哪个控制点上；没有就是 null */
export function handleAt(sel: Rect | null, p: Pt, grab = GRAB): Handle | null {
  if (!sel) return null;
  const pts = handlePoints(sel);
  return HANDLES.find((h) => Math.abs(pts[h].x - p.x) <= grab && Math.abs(pts[h].y - p.y) <= grab) ?? null;
}

/**
 * 拖动某个控制点之后的新矩形。
 *
 * 拖过头（把左边拖到右边去了）交给 `normRect` 规整，所以选区不会变成负宽高；
 * 指针先按屏幕夹一遍，拽出屏幕也不会把选区带出去。
 */
export function resized(r: Rect, h: Handle, p: Pt, bounds: { w: number; h: number }): Rect {
  let [x0, y0, x1, y1] = [r.x, r.y, r.x + r.w, r.y + r.h];
  const clamp = (v: number, lo: number, hi: number) => Math.min(Math.max(v, lo), hi);
  const q = { x: clamp(p.x, 0, bounds.w), y: clamp(p.y, 0, bounds.h) };
  if (h.includes("w")) x0 = q.x;
  if (h.includes("e")) x1 = q.x;
  if (h.includes("n")) y0 = q.y;
  if (h.includes("s")) y1 = q.y;
  return normRect({ x: x0, y: y0 }, { x: x1, y: y1 });
}

const clamp = (v: number, lo: number, hi: number) => Math.max(lo, Math.min(hi, v));

/**
 * 工具栏摆哪：选区下方右对齐；下面放不下就放上方；上面也放不下就压在选区内底部。
 * 无论如何不出屏幕（留 8 的边）
 */
export function toolbarPlace(sel: Rect, screen: { w: number; h: number }, bar: { w: number; h: number }): Pt {
  const x = clamp(sel.x + sel.w - bar.w, 8, screen.w - bar.w - 8);
  let y = sel.y + sel.h + 8;
  if (y + bar.h > screen.h - 8) y = sel.y - bar.h - 8;
  if (y < 8) y = sel.y + sel.h - bar.h - 8;
  return { x, y: clamp(y, 8, screen.h - bar.h - 8) };
}

/**
 * 识别结果面板摆哪：选区右边；右边放不下放左边；两边都放不下就贴屏幕右沿。
 * 高度最多 560，屏幕矮就让着屏幕
 */
export function ocrPlace(sel: Rect, screen: { w: number; h: number }, width: number): Pt & { h: number } {
  const h = Math.min(560, screen.h - 48);
  let x = sel.x + sel.w + 12;
  if (x + width > screen.w - 12) x = sel.x - width - 12;
  if (x < 12) x = screen.w - width - 12;
  return { x, y: clamp(sel.y, 24, screen.h - h - 24), h };
}
