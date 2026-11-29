// 跑法：node --test src/shot/geometry.test.ts（Node 22.6+ 直接跑 TS）
import { test } from "node:test";
import assert from "node:assert/strict";
import {
  handleAt,
  handlePoints,
  normRect,
  ocrPlace,
  resized,
  toolbarPlace,
  HANDLES,
  HANDLE_CURSOR,
} from "./geometry.ts";

const rect = { x: 100, y: 100, w: 200, h: 100 };
const screen = { w: 1440, h: 900 };

test("八个控制点落在选区的角和边中点上", () => {
  const p = handlePoints(rect);
  assert.deepEqual(p.nw, { x: 100, y: 100 });
  assert.deepEqual(p.se, { x: 300, y: 200 });
  assert.deepEqual(p.n, { x: 200, y: 100 }, "上边中点");
  assert.deepEqual(p.w, { x: 100, y: 150 }, "左边中点");
  assert.equal(new Set(HANDLES).size, 8);
});

test("控制点有容差，差几像素也拽得住", () => {
  assert.equal(handleAt(rect, { x: 100, y: 100 }), "nw");
  assert.equal(handleAt(rect, { x: 104, y: 103 }), "nw", "差 4 像素仍算命中");
  assert.equal(handleAt(rect, { x: 112, y: 100 }), null, "差太远就不算了");
  assert.equal(handleAt(null, { x: 100, y: 100 }), null, "没有选区时谁也不命中");
});

test("每个控制点都有对应的鼠标指针", () => {
  for (const h of HANDLES) assert.ok(HANDLE_CURSOR[h], `${h} 没有指针`);
  assert.equal(HANDLE_CURSOR.nw, HANDLE_CURSOR.se, "对角线上的两个方向一致");
});

test("拖动控制点只动它那一侧", () => {
  // 拖右下角：左上角不动
  assert.deepEqual(resized(rect, "se", { x: 400, y: 300 }, screen), { x: 100, y: 100, w: 300, h: 200 });
  // 拖上边：只改 y 和高，x 和宽不动
  assert.deepEqual(resized(rect, "n", { x: 999, y: 50 }, screen), { x: 100, y: 50, w: 200, h: 150 });
  // 拖左边：只改 x 和宽
  assert.deepEqual(resized(rect, "w", { x: 50, y: 999 }, screen), { x: 50, y: 100, w: 250, h: 100 });
});

test("拖过头不会得到负的宽高", () => {
  // 把左边一路拖到右边界的右侧：规整之后仍是正常矩形
  const r = resized(rect, "w", { x: 500, y: 150 }, screen);
  assert.ok(r.w > 0 && r.h > 0, `实际 ${JSON.stringify(r)}`);
  assert.deepEqual(r, { x: 300, y: 100, w: 200, h: 100 });
});

test("拽出屏幕时按屏幕边缘夹住", () => {
  assert.deepEqual(resized(rect, "se", { x: 99999, y: 99999 }, screen), {
    x: 100,
    y: 100,
    w: screen.w - 100,
    h: screen.h - 100,
  });
  assert.deepEqual(resized(rect, "nw", { x: -50, y: -50 }, screen), { x: 0, y: 0, w: 300, h: 200 });
});

test("两点规整成矩形：反着拖也不会出现负的宽高", () => {
  assert.deepEqual(normRect({ x: 300, y: 200 }, { x: 100, y: 100 }), { x: 100, y: 100, w: 200, h: 100 });
  assert.deepEqual(normRect({ x: 5, y: 5 }, { x: 5, y: 5 }), { x: 5, y: 5, w: 0, h: 0 });
});

test("工具栏：下方放得下就在下方，右边对齐选区", () => {
  const p = toolbarPlace(rect, screen, { w: 120, h: 44 });
  assert.deepEqual(p, { x: 180, y: 208 });
});

test("工具栏：选区贴底就翻到上方；上下都没地方就压在选区里", () => {
  const low = { x: 100, y: 700, w: 200, h: 190 };
  assert.equal(toolbarPlace(low, screen, { w: 120, h: 44 }).y, 700 - 44 - 8);
  const full = { x: 0, y: 0, w: 1440, h: 900 };
  const p = toolbarPlace(full, screen, { w: 560, h: 44 });
  assert.equal(p.y, 900 - 44 - 8);
  assert.ok(p.x >= 8 && p.x + 560 <= 1440 - 8, "不出屏幕");
});

test("识别面板：右边放不下放左边，都放不下贴右沿", () => {
  assert.equal(ocrPlace(rect, screen, 480).x, 312);
  const right = { x: 1100, y: 100, w: 300, h: 100 };
  assert.equal(ocrPlace(right, screen, 480).x, 1100 - 480 - 12);
  const wide = { x: 200, y: 100, w: 1200, h: 100 };
  assert.equal(ocrPlace(wide, screen, 480).x, 1440 - 480 - 12);
  // 矮屏：高度让着屏幕
  assert.equal(ocrPlace(rect, { w: 1440, h: 500 }, 480).h, 452);
});
