import { api } from "./api";

/**
 * 界面上那些本地筛选框的模糊匹配：**支持拼音**（全拼、首字母）。
 *
 * 匹配本身在 Rust 那边做（和搜索框、书签用的是同一套拼音表与打分规则），
 * 这里只负责「输入变了就去问一次、过期的结果丢掉」。
 *
 * ```svelte
 * const found = fuzzy(() => tags, () => filter, (t) => t.name);
 * {#each found.list as t}…{/each}
 * ```
 *
 * 要在组件顶层调用（内部用了 `$effect`）。查询为空时原样返回整份列表，不走 IPC。
 */
export function fuzzy<T>(items: () => T[], query: () => string, key: (item: T) => string) {
  let result = $state<T[]>([]);
  let seq = 0;

  $effect(() => {
    const list = items();
    const q = query().trim();
    const mine = ++seq;
    if (!q) {
      result = list;
      return;
    }
    api
      .fuzzyFilter(q, list.map(key))
      // 异步回来时输入可能又变了，过期的结果直接丢
      .then((idx) => {
        if (mine === seq) result = idx.map((i) => list[i]).filter((x) => x !== undefined);
      })
      .catch(() => {
        if (mine === seq) result = [];
      });
  });

  return {
    get list() {
      return result;
    },
  };
}
