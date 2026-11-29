// 跑法：node --test src/clipboard/menu.test.ts
import { test } from "node:test";
import assert from "node:assert/strict";
import { clipMenu, looksLikeJson, type MenuContext } from "./menu.ts";
import type { ClipItem } from "../lib/api.ts";

const clip = (over: Partial<ClipItem> = {}): ClipItem => ({
  id: 1,
  kind: "text",
  title: "",
  meta: "3",
  source_app: "Chrome",
  favorite: false,
  tags: [],
  used_at: 0,
  has_ocr: false,
  thumb: null,
  image: null,
  preview: "abc",
  more: false,
  ...over,
});

const ctx = (over: Partial<MenuContext> = {}): MenuContext => ({
  current: clip(),
  pickedCount: 1,
  expanded: false,
  clipped: false,
  allFavorite: false,
  bothJson: false,
  isJson: false,
  actions: [],
  ...over,
});

const ids = (c: MenuContext) => clipMenu(c).map((i) => i.id);
const named = (c: MenuContext, id: string) => clipMenu(c).find((i) => i.id === id)?.name;

test("单选文本：粘贴、复制、收藏、标签、统计字数、删除", () => {
  assert.deepEqual(ids(ctx()), ["paste", "copy", "fav", "tags", "edit", "stats", "delete"]);
});

test("多选时文案带上条数，并且去掉只对单条有意义的那些", () => {
  const c = ctx({ pickedCount: 3 });
  assert.equal(named(c, "paste"), "按顺序粘贴 3 条");
  assert.equal(named(c, "copy"), "复制 3 条");
  assert.equal(named(c, "delete"), "删除 3 条");
  for (const gone of ["tags", "edit", "stats", "expand", "ocr", "reveal"]) {
    assert.ok(!ids(c).includes(gone), `多选时不该有「${gone}」`);
  }
});

test("「展开」只在真有东西可展开时出现", () => {
  assert.ok(!ids(ctx()).includes("expand"), "没截断、也不是图片，就不给");
  assert.ok(ids(ctx({ clipped: true })).includes("expand"), "被行数截断了");
  assert.ok(ids(ctx({ current: clip({ more: true }) })).includes("expand"), "内容没取全");
  assert.ok(ids(ctx({ current: clip({ kind: "image" }) })).includes("expand"), "图片总能看大图");
  assert.equal(named(ctx({ clipped: true, expanded: true }), "expand"), "收起");
});

test("按内容类型给对应的那几条", () => {
  const img = ctx({ current: clip({ kind: "image" }) });
  assert.ok(ids(img).includes("ocr"));
  assert.ok(ids(img).includes("reveal"), "图片能在访达里显示");
  assert.ok(!ids(img).includes("stats"), "图片没有字数可统计");
  assert.equal(named(img, "ocr"), "识别文字（OCR）");
  assert.equal(named(ctx({ current: clip({ kind: "image", has_ocr: true }) }), "ocr"), "查看识别文字");

  assert.ok(ids(ctx({ isJson: true })).includes("json"));
  assert.ok(!ids(ctx()).includes("reveal"), "纯文本不在访达里显示");
});

test("自定义操作接在类型相关那一组后面", () => {
  const c = ctx({ actions: [{ id: "up", name: "转为大写" }] });
  assert.ok(ids(c).includes("custom:up"));
  assert.equal(named(c, "custom:up"), "转为大写");
});

test("「对比这 2 条 JSON」只在选中两条且都像 JSON 时出现", () => {
  assert.ok(!ids(ctx()).includes("json-diff"));
  assert.ok(ids(ctx({ pickedCount: 2, bothJson: true })).includes("json-diff"));
});

test("收藏那一条按当前状态换文案", () => {
  assert.equal(named(ctx(), "fav"), "收藏");
  assert.equal(named(ctx({ allFavorite: true }), "fav"), "取消收藏");
});

test("删除永远在最后，并且是危险项", () => {
  for (const c of [ctx(), ctx({ pickedCount: 5 }), ctx({ current: clip({ kind: "image" }) })]) {
    const items = clipMenu(c);
    const last = items[items.length - 1];
    assert.equal(last.id, "delete");
    assert.equal(last.danger, true);
    assert.equal(last.sep, true, "删除前面要有分隔线");
  }
});

test("认 JSON：花括号、方括号、被转义成字符串的都算", () => {
  assert.ok(looksLikeJson("text", '{"a":1}'));
  assert.ok(looksLikeJson("text", "  [1,2]"));
  assert.ok(looksLikeJson("text", '"{\\"a\\":1}"'), "从日志里抄出来的那种");
  assert.ok(!looksLikeJson("text", "hello"));
  assert.ok(!looksLikeJson("image", "{}"), "图片不是 JSON");
});
