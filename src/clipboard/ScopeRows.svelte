<script lang="ts">
  /**
   * 「搜索范围」两行：只在最近 N 条 / 最近 N 天里找。
   *
   * 限的是**在多少条里找**，不是返回几条——条数限制放在匹配之后等于还是全表扫
   * 一遍，一点都没省。剪贴板和收藏各有一份，所以抽出来。
   */
  import type { SearchScope } from "../lib/api";

  let {
    scope,
    what,
    onChange,
  }: {
    scope: SearchScope;
    /** 「最近 N 条…」里那个量词前的名字，如「历史」「收藏」 */
    what: string;
    onChange: (next: SearchScope) => void;
  } = $props();

  const ITEM_OPTIONS: [number, string][] = [
    [100, "最近 100 条"],
    [300, "最近 300 条"],
    [500, "最近 500 条"],
    [1000, "最近 1000 条"],
    [0, "不限条数"],
  ];

  /** 可选的天数，0 表示不限 */
  const DAYS = [1, 3, 5, 7, 10, 15, 30, 45, 60, 90, 360, 0];
  const dayLabel = (d: number) => (d === 0 ? "不限时间" : `最近 ${d} 天`);
  // 以前能选「最近一年」（365），不在现在这份清单里。已经存着的值照样列出来，
  // 不然下拉框会显示成空白，看着像没配
  const dayOptions = $derived(
    DAYS.includes(scope.max_days)
      ? DAYS
      : [...DAYS.filter((d) => d !== 0 && d < scope.max_days), scope.max_days, ...DAYS.filter((d) => d === 0 || d > scope.max_days)],
  );

  const num = (e: Event) => Number((e.currentTarget as HTMLSelectElement).value);

  const both = $derived(scope.max_items > 0 && scope.max_days > 0);
</script>

<div class="row">
  <div class="label">
    <span>只在最近这么多条里找</span>
    <span class="hint">
      超出范围的还在库里、照样能往下翻，只是不参与搜索匹配
    </span>
  </div>
  <select class="select" value={scope.max_items} onchange={(e) => onChange({ ...scope, max_items: num(e) })}>
    {#each ITEM_OPTIONS as [v, label] (v)}<option value={v}>{label}</option>{/each}
  </select>
</div>

<div class="row">
  <div class="label">
    <span>只在这段时间里找</span>
    <span class="hint">
      {both
        ? "和上面那条取交集：两个条件都满足才参与匹配"
        : `${what}攒久了之后，很久以前那条就算搜出来也多半不是你要的`}
    </span>
  </div>
  <select class="select" value={scope.max_days} onchange={(e) => onChange({ ...scope, max_days: num(e) })}>
    {#each dayOptions as d (d)}<option value={d}>{dayLabel(d)}</option>{/each}
  </select>
</div>
