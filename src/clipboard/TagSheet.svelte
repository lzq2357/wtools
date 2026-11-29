<script lang="ts">
  /**
   * 给一条记录加 / 删标签。加标签会连带收藏（后端的规矩，这里照实说明）。
   *
   * 标签攒多了之后，把全部标签平铺成一墙按钮就没法用了（找一个要满屏扫）。
   * 所以这里是「一个输入框 + 一个候选列表」：打字即筛选，↑↓ 选，回车确定；
   * 没有匹配的就把这段文字当新标签建出来——找已有的和建新的是同一条路径，
   * 不用先决定「我是要选还是要建」。
   */
  import { api, type ClipItem, type TagCount } from "../lib/api";
  import { fail } from "../lib/feedback.svelte";
  import { fuzzy } from "../lib/fuzzy.svelte";
  import Sheet from "../lib/Sheet.svelte";

  let {
    item,
    all,
    onChanged,
    onClose,
  }: {
    item: ClipItem;
    /** 已有的全部标签（带条数，常用的排前面） */
    all: TagCount[];
    /** 标签改完了，让宿主刷新列表 */
    onChanged: () => Promise<void> | void;
    onClose: () => void;
  } = $props();

  type Row = { kind: "create"; name: string } | { kind: "tag"; name: string; count: number };

  let draft = $state("");
  let cursor = $state(0);
  let listBox = $state<HTMLDivElement>();

  const typed = $derived(draft.trim());
  /** 常用的排前面，同样常用的按名字 */
  const sorted = $derived([...all].sort((a, b) => b.count - a.count || a.name.localeCompare(b.name)));
  /** 匹配到的已有标签。支持拼音：标签基本都是中文，打「sjk」就该找到「数据库」 */
  const found = fuzzy(
    () => sorted,
    () => typed,
    (t) => t.name,
  );
  const matches = $derived(found.list);
  const exists = $derived(all.some((t) => t.name === typed));
  const rows = $derived<Row[]>([
    ...(typed && !exists ? [{ kind: "create" as const, name: typed }] : []),
    ...matches.map((t) => ({ kind: "tag" as const, name: t.name, count: t.count })),
  ]);

  // 候选变了（打字、加完一个标签）之后，光标不能指到列表外面去
  $effect(() => {
    if (cursor >= rows.length) cursor = Math.max(0, rows.length - 1);
  });

  async function set(tags: string[]) {
    try {
      await api.clipSetTags(item.id, tags);
      await onChanged();
    } catch (e) {
      fail(e);
    }
  }

  const remove = (t: string) => set(item.tags.filter((x) => x !== t));

  async function toggle(name: string) {
    if (item.tags.includes(name)) await remove(name);
    else await set([...item.tags, name]);
  }

  /** 回车：选中那一行。新建行就把输入框清掉，接着能连加下一个 */
  async function activate(i = cursor) {
    const row = rows[i];
    if (!row) return;
    if (row.kind === "create") draft = "";
    await toggle(row.name);
  }

  async function move(dir: number) {
    if (!rows.length) return;
    cursor = (cursor + dir + rows.length) % rows.length;
    await Promise.resolve();
    listBox?.children[cursor]?.scrollIntoView({ block: "nearest" });
  }

  function onKeydown(e: KeyboardEvent) {
    if (e.isComposing) return;
    if (e.key === "ArrowDown") {
      e.preventDefault();
      move(1);
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      move(-1);
    } else if (e.key === "Enter") {
      e.preventDefault();
      activate();
    } else if (e.key === "Backspace" && !draft && item.tags.length) {
      // 输入框空着还按退格：摘掉最后一个，和各处的标签输入框一个习惯
      e.preventDefault();
      remove(item.tags[item.tags.length - 1]);
    }
  }
</script>

<Sheet title="编辑标签" hint="加标签会自动收藏" width={420} {onClose}>
  {#snippet actions()}
    <button class="btn sm" onclick={onClose}>完成</button>
  {/snippet}

  <div class="tag-list">
    {#each item.tags as t (t)}
      <span class="chip">#{t}<button onclick={() => remove(t)} title="移除">×</button></span>
    {:else}
      <span class="hint">还没有标签</span>
    {/each}
  </div>

  <!-- svelte-ignore a11y_autofocus -->
  <input
    class="input"
    bind:value={draft}
    placeholder={all.length ? `搜索或新建标签（共 ${all.length} 个）` : "输入标签，回车新建"}
    autofocus
    spellcheck="false"
    onkeydown={onKeydown}
  />

  <div class="rows" bind:this={listBox}>
    {#each rows as row, i (row.kind + row.name)}
      {@const on = item.tags.includes(row.name)}
      <button class="row" class:sel={i === cursor} class:on onmousemove={() => (cursor = i)} onclick={() => activate(i)}>
        <span class="mark">{on ? "✓" : ""}</span>
        {#if row.kind === "create"}
          <span class="name">新建 #{row.name}</span>
        {:else}
          <span class="name">#{row.name}</span>
          <span class="spacer"></span>
          <span class="hint">{row.count}</span>
        {/if}
      </button>
    {:else}
      <p class="empty">还没有任何标签，打几个字按回车就建一个</p>
    {/each}
  </div>
  <p class="hint foot"><kbd>↑↓</kbd> 选 · <kbd>↩</kbd> 加 / 去掉 · <kbd>⌫</kbd> 摘掉最后一个</p>
</Sheet>

<style>
  .tag-list {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--sp-1h);
  }

  .input {
    height: var(--h-lg);
  }

  /* 候选列表：固定高度自己滚，标签再多也不会把弹窗撑开 */
  .rows {
    min-height: 0;
    max-height: 220px;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 1px;
  }

  .row {
    display: flex;
    align-items: center;
    gap: var(--sp-2);
    width: 100%;
    border: 0;
    border-radius: var(--r-sm);
    background: none;
    color: var(--text);
    text-align: left;
    padding: var(--sp-1) var(--sp-1h);
    font-size: var(--fs-md);
    cursor: default;
  }

  .row.sel {
    background: var(--selected);
  }

  .mark {
    width: 12px;
    flex: none;
    color: var(--accent);
  }

  .name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .empty {
    padding: var(--sp-3) var(--sp-1h);
    color: var(--text-secondary);
    font-size: var(--fs-sm);
  }

  .foot {
    font-size: var(--fs-xs);
  }
</style>
