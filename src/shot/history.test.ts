// 跑法：node --test src/shot/history.test.ts
import { test } from "node:test";
import assert from "node:assert/strict";
import { emptyHistory, record, redo, undo } from "./history.ts";

test("撤销回到上一步，重做再回来", () => {
  let h = emptyHistory<string>();
  h = record(h, "空");
  h = record(h, "一笔");
  const u = undo(h, "两笔")!;
  assert.equal(u.state, "一笔");
  const r = redo(u.history, u.state)!;
  assert.equal(r.state, "两笔");
});

test("没得撤、没得重做时返回 null，而不是给个 undefined 状态", () => {
  const h = emptyHistory<string>();
  assert.equal(undo(h, "x"), null);
  assert.equal(redo(h, "x"), null);
});

test("撤销后做了新动作，重做就作废", () => {
  let h = record(record(emptyHistory<string>(), "空"), "一笔");
  const u = undo(h, "两笔")!;
  h = record(u.history, u.state); // 在「一笔」上画了别的
  assert.equal(redo(h, "一笔+别的"), null, "「两笔」那一步不该还能接回来");
});
