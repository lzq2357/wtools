/**
 * 列表多选的三条规则，纯函数。
 *
 * 和访达、表格软件一个手感：⌘ 点是逐条加减，⇧ 点是从光标连到这里，
 * ⇧ 方向键是把光标经过的那条加进来。原来散在组件的点击和按键处理里，
 * 顺序这类细节（连选的顺序决定「粘贴第 N 条」的次序）没法单独验。
 *
 * `picked` 里存的是 id，**顺序有意义**：就是选中的先后。
 */

/** ⌘ 点：有就去掉，没有就加上。还没选过任何一条时，光标那条算已选（`cursorId`） */
export function toggle(picked: number[], id: number, cursorId?: number): number[] {
  const base = picked.length ? picked : cursorId === undefined ? [] : [cursorId];
  return base.includes(id) ? base.filter((x) => x !== id) : [...base, id];
}

/**
 * ⇧ 点：从光标位置连选到点的这一条。
 * 新连上的这一段排在最后，方向跟着手走（往上连就是从下到上）
 */
export function range(picked: number[], ids: number[], from: number, to: number): number[] {
  const span = from <= to ? ids.slice(from, to + 1) : ids.slice(to, from + 1).reverse();
  return [...picked.filter((id) => !span.includes(id)), ...span];
}

/** ⇧ 方向键：把光标新到的那条加进来。还没选过时，出发的那条也算上 */
export function extend(picked: number[], fromId: number, toId: number | undefined): number[] {
  const base = picked.length ? picked : [fromId];
  return toId !== undefined && !base.includes(toId) ? [...base, toId] : base;
}
