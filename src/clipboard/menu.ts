/**
 * 剪贴板右键菜单里**出现哪些条目、叫什么名字**。
 *
 * 只做决定，不做动作：每条只给 id 和文案，按下去干什么由视图按 id 分发。
 * 抽出来是因为这里分支密集——单选还是多选、是文本还是图片、认不认得出是 JSON、
 * 有没有被行数截断——放在组件里只能靠手点一遍确认，放这儿能直接跑测试。
 */
import type { ClipItem, ClipKind } from "../lib/api";

export interface MenuSpec {
  id: string;
  name: string;
  /** 右侧的快捷键提示 */
  hint?: string;
  danger?: boolean;
  /** 在这一项之前画一条分隔线 */
  sep?: boolean;
}

export interface MenuContext {
  /** 光标所在的那条 */
  current: ClipItem;
  /** 多选了几条；0 或 1 表示没在多选 */
  pickedCount: number;
  /** 当前这条展开着 */
  expanded: boolean;
  /** 当前这条的内容被行数截断了（截断了才值得给「展开」） */
  clipped: boolean;
  /** 要操作的那些条目是不是都已收藏 */
  allFavorite: boolean;
  /** 选中的正好两条、而且都像 JSON */
  bothJson: boolean;
  /** 当前这条看起来是 JSON */
  isJson: boolean;
  /** 适用于当前这条类型的自定义操作 */
  actions: { id: string; name: string }[];
}

/** 文本以 `{` `[` 开头（或是被转义成字符串的 JSON）就当它是 JSON */
export const looksLikeJson = (kind: ClipKind, preview: string) =>
  kind === "text" && /^\s*"?[{[]/.test(preview);

export function clipMenu(ctx: MenuContext): MenuSpec[] {
  const { current: c, pickedCount } = ctx;
  const multi = pickedCount > 1;
  const items: MenuSpec[] = [
    { id: "paste", name: multi ? `按顺序粘贴 ${pickedCount} 条` : "粘贴", hint: "↩" },
    { id: "copy", name: multi ? `复制 ${pickedCount} 条` : "仅复制", hint: "⌘C" },
  ];
  // 展开只对单条有意义，而且得真有东西可展开
  if (!multi && (c.kind === "image" || ctx.clipped || c.more)) {
    items.push({ id: "expand", name: ctx.expanded ? "收起" : "展开", hint: "⌘E" });
  }
  items.push({ id: "fav", name: ctx.allFavorite ? "取消收藏" : "收藏", hint: "⌘S", sep: true });

  if (!multi) {
    items.push({ id: "tags", name: "编辑标签…" });
    // 起名字、改正文、开关模板。没收藏的保存后会顺带收藏，名字上说清楚
    items.push({ id: "edit", name: c.favorite ? "编辑…" : "编辑并收藏…" });
    // 跟内容类型有关的那几条单独起一组，组前面画条线
    const typed: MenuSpec[] = [];
    if (c.kind === "text") typed.push({ id: "stats", name: "统计字数" });
    if (ctx.isJson) typed.push({ id: "json", name: "JSON 格式化" });
    if (c.kind === "image") {
      typed.push({ id: "ocr", name: c.has_ocr ? "查看识别文字" : "识别文字（OCR）" });
    }
    if (c.kind !== "text") typed.push({ id: "reveal", name: "在访达中显示" });
    for (const a of ctx.actions) typed.push({ id: `custom:${a.id}`, name: a.name });
    if (typed.length) typed[0].sep = true;
    items.push(...typed);
  }

  if (ctx.bothJson) {
    items.push({ id: "json-diff", name: "对比这 2 条 JSON", sep: true });
  }
  items.push({
    id: "delete",
    name: multi ? `删除 ${pickedCount} 条` : "删除",
    hint: "⌘⌫",
    danger: true,
    sep: true,
  });
  return items;
}
