// 跑法：node --test src/clipboard/selection.test.ts
import { test } from "node:test";
import assert from "node:assert/strict";
import { extend, range, toggle } from "./selection.ts";

const ids = [10, 20, 30, 40, 50];

test("⌘ 点：逐条加减；第一次点时光标那条算已选", () => {
  assert.deepEqual(toggle([], 30, 10), [10, 30]);
  assert.deepEqual(toggle([10, 30], 10), [30]);
  assert.deepEqual(toggle([], 30), [30]);
});

test("⇧ 点：连选的顺序跟着手走", () => {
  assert.deepEqual(range([], ids, 1, 3), [20, 30, 40]);
  assert.deepEqual(range([], ids, 3, 1), [40, 30, 20], "往上连就是从下到上");
});

test("⇧ 点：已经选过的挪到新这一段里，不重复", () => {
  assert.deepEqual(range([50, 30], ids, 1, 3), [50, 20, 30, 40]);
});

test("⇧ 方向键：出发那条也算上，走到头不再加", () => {
  assert.deepEqual(extend([], 20, 30), [20, 30]);
  assert.deepEqual(extend([20, 30], 30, 40), [20, 30, 40]);
  assert.deepEqual(extend([20, 30], 30, 20), [20, 30], "回头经过已选的不重复加");
  assert.deepEqual(extend([20], 20, undefined), [20]);
});
