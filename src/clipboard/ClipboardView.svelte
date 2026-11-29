<script lang="ts">
  import { listen } from "@tauri-apps/api/event";
  import { onMount, tick, untrack } from "svelte";
  import { api, type ClipFilter, type ClipItem, type CustomAction } from "../lib/api";
  import { fail, notify } from "../lib/feedback.svelte";
  import ContextMenu, { type MenuItem } from "../lib/ContextMenu.svelte";
  import { clipMenu, looksLikeJson as isJsonText } from "./menu";
  import OcrPanel from "../lib/OcrPanel.svelte";
  import ClipRow from "./ClipRow.svelte";
  import BulkSheet, { type BulkMode } from "./BulkSheet.svelte";
  import ClipSheet, { type Sheet } from "./ClipSheet.svelte";
  import TagSheet from "./TagSheet.svelte";

  /** history = 剪贴板历史；favorite = 单独的收藏页（同一套列表，只看收藏） */
  type Mode = "history" | "favorite";
  let {
    showSeq,
    resetSeq,
    onBack,
    mode = "history",
  }: { showSeq: number; resetSeq: number; onBack: () => void; mode?: Mode } = $props();

  const SINGLE_FILTERS: [ClipFilter, string][] = [
    ["all", "全部"],
    ["text", "文本"],
    ["image", "图片"],
    ["files", "文件"],
    ["favorite", "★ 收藏"],
  ];
  const HISTORY_FILTERS = SINGLE_FILTERS.slice(0, 4);

  type Layout = "single" | "dual";
  interface Col {
    key: "single" | "history" | "favorite";
    filter: ClipFilter;
    tag: string | null;
    items: ClipItem[];
    cursor: number;
  }
  let layout = $state<Layout>("dual");
  let maxLines = $state(4);
  let cols = $state<Col[]>([]);
  let active = $state(0);
  let query = $state("");
  let tags = $state<string[]>([]);
  /** 多选：按选择顺序记录 id */
  let picked = $state<number[]>([]);
  let expanded = $state<Set<number>>(new Set());
  /** 被行数截断、需要显示「展开」的记录 */
  let clipped = $state<Set<number>>(new Set());
  let fullText = $state<Record<number, string>>({});
  let customActions = $state<CustomAction[]>([]);
  let ocrId = $state<number | null>(null);
  let sheet = $state<Sheet | null>(null);
  let menu = $state<{ x: number; y: number } | null>(null);
  let menuIndex = $state(0);
  let tagEditId = $state<number | null>(null);
  /** 批量收藏 / 批量删除（只在收藏页给）：维护一份清单时不用一条条点 */
  let bulk = $state<BulkMode | null>(null);
  let input: HTMLInputElement;
  const lists: (HTMLUListElement | undefined)[] = $state([]);
  const loadSeq: number[] = [];

  const col = $derived(cols[active]);
  const current = $derived(col?.items[col.cursor]);
  const allItems = $derived(cols.flatMap((c) => c.items));
  const pickedItems = $derived(
    picked.map((id) => allItems.find((i) => i.id === id)).filter((i): i is ClipItem => !!i),
  );
  /** 当前要操作的记录：多选时为所选（按选择顺序），否则为光标所在项 */
  const targets = $derived(picked.length ? pickedItems : current ? [current] : []);

  function makeCols(l: Layout): Col[] {
    if (mode === "favorite") {
      return [{ key: "favorite", filter: "favorite", tag: null, items: [], cursor: 0 }];
    }
    return l === "dual"
      ? [
          { key: "history", filter: "all", tag: null, items: [], cursor: 0 },
          { key: "favorite", filter: "favorite", tag: null, items: [], cursor: 0 },
        ]
      : [{ key: "single", filter: "all", tag: null, items: [], cursor: 0 }];
  }

  async function loadCol(i: number, keep = false) {
    const c = cols[i];
    if (!c) return;
    const mySeq = (loadSeq[i] = (loadSeq[i] ?? 0) + 1);
    const res = await api.clipList(query, c.filter, c.filter === "favorite" ? c.tag : null);
    if (mySeq !== loadSeq[i] || !cols[i]) return;
    const prevId = c.items[c.cursor]?.id;
    const idx = keep ? res.findIndex((it) => it.id === prevId) : -1;
    cols[i].items = res;
    cols[i].cursor = idx >= 0 ? idx : 0;
  }

  async function loadAll(keep = false) {
    await Promise.all(cols.map((_, i) => loadCol(i, keep)));
    const ids = new Set(allItems.map((i) => i.id));
    picked = picked.filter((id) => ids.has(id));
  }

  async function loadTags() {
    tags = await api.clipTags();
    for (const c of cols) if (c.tag && !tags.includes(c.tag)) c.tag = null;
  }

  function setLayout(l: Layout) {
    layout = l;
    cols = makeCols(l);
    active = 0;
    picked = [];
    loadAll();
  }

  // 搜索词变化：所有栏一起筛选
  $effect(() => {
    void query;
    untrack(() => {
      picked = [];
      loadAll();
    });
  });

  // 每次呼出：聚焦输入框、把列表刷新一遍（隐藏期间可能又复制了东西）。
  // 窗口尺寸由 launcher/App 管；查询词和光标位置都留着——隔几秒再呼出还是上次那一屏
  $effect(() => {
    void showSeq;
    untrack(() => {
      menu = null;
      tick().then(() => input?.focus());
      loadAll(true);
    });
  });

  // 保留现场到期（或首次进入）：清空查询与选择，按设置重新初始化布局
  $effect(() => {
    void resetSeq;
    untrack(async () => {
      query = "";
      ocrId = null;
      sheet = null;
      menu = null;
      tagEditId = null;
      bulk = null;
      picked = [];
      expanded = new Set();
      const s = await api.getClipboardSettings();
      customActions = s.actions;
      maxLines = s.max_lines;
      setLayout(mode === "favorite" ? "single" : s.layout);
      loadTags();
    });
  });

  // ---------- 选择 ----------

  async function moveCursor(index: number, extend: boolean) {
    const c = col;
    if (!c || !c.items.length) return;
    index = Math.max(0, Math.min(index, c.items.length - 1));
    if (extend && current) {
      const base = picked.length ? picked : [current.id];
      const target = c.items[index];
      picked = target && !base.includes(target.id) ? [...base, target.id] : base;
    } else if (!extend) {
      picked = [];
    }
    c.cursor = index;
    await tick();
    lists[active]?.children[index]?.scrollIntoView({ block: "nearest" });
  }

  function onItemClick(e: MouseEvent, ci: number, index: number) {
    const c = cols[ci];
    const item = c.items[index];
    const prev = current;
    active = ci;
    if (e.metaKey) {
      const base = picked.length ? picked : prev ? [prev.id] : [];
      picked = base.includes(item.id) ? base.filter((id) => id !== item.id) : [...base, item.id];
    } else if (e.shiftKey && prev && cols[ci].items.includes(prev)) {
      const a = c.cursor;
      const range = (a <= index ? c.items.slice(a, index + 1) : c.items.slice(index, a + 1).reverse()).map((i) => i.id);
      picked = [...new Set([...picked.filter((id) => !range.includes(id)), ...range])];
    } else {
      picked = [];
    }
    c.cursor = index;
  }

  function switchColumn(dir: number) {
    if (cols.length < 2) return;
    active = (active + dir + cols.length) % cols.length;
  }

  function cycleFilter(dir: number) {
    const c = cols[0];
    const i = SINGLE_FILTERS.findIndex(([f]) => f === c.filter);
    c.filter = SINGLE_FILTERS[(i + dir + SINGLE_FILTERS.length) % SINGLE_FILTERS.length][0];
    c.tag = null;
    loadCol(0);
  }

  /** 收藏页按 tab 轮换标签：全部 → #标签1 → #标签2 → … */
  function cycleTag(dir: number) {
    const c = cols[0];
    if (!c || tags.length === 0) return;
    const ring: (string | null)[] = [null, ...tags];
    const i = ring.indexOf(c.tag);
    setTag(0, ring[(i + dir + ring.length) % ring.length]);
  }

  function setFilter(ci: number, f: ClipFilter) {
    cols[ci].filter = f;
    if (f !== "favorite") cols[ci].tag = null;
    active = ci;
    loadCol(ci);
  }

  function setTag(ci: number, t: string | null) {
    cols[ci].tag = t;
    active = ci;
    loadCol(ci);
  }

  // ---------- 展开 ----------

  async function toggleExpand(item: ClipItem) {
    const next = new Set(expanded);
    if (next.has(item.id)) {
      next.delete(item.id);
    } else {
      next.add(item.id);
      if (item.kind === "text" && item.more && fullText[item.id] === undefined) {
        const d = await api.clipDetail(item.id);
        fullText = { ...fullText, [item.id]: d.text ?? "" };
      }
    }
    expanded = next;
  }

  /** 行量完自己有没有被截断，上报回来——右键菜单要据此决定给不给「展开」 */
  function setClipped(id: number, over: boolean) {
    if (over === clipped.has(id)) return;
    const next = new Set(clipped);
    if (over) next.add(id);
    else next.delete(id);
    clipped = next;
  }

  // ---------- 操作 ----------

  async function deliver(paste: boolean, list = targets) {
    if (!list.length) return;
    try {
      await api.clipPaste(
        list.map((i) => i.id),
        paste,
      );
    } catch (e) {
      fail(e);
    }
  }

  async function toggleFavorite() {
    if (!targets.length) return;
    const fav = !targets.every((t) => t.favorite);
    await api.clipFavorite(
      targets.map((t) => t.id),
      fav,
    );
    await loadAll(true);
    await loadTags();
  }

  async function remove() {
    if (!targets.length) return;
    await api.clipDelete(targets.map((t) => t.id));
    picked = [];
    await loadAll(true);
    await loadTags();
  }

  async function textOf(item: ClipItem): Promise<string> {
    if (!item.more) return item.preview;
    if (fullText[item.id] === undefined) {
      const d = await api.clipDetail(item.id);
      fullText = { ...fullText, [item.id]: d.text ?? "" };
    }
    return fullText[item.id];
  }

  async function runCustom(a: CustomAction, item: ClipItem) {
    try {
      const r = await api.clipRunAction(a.id, item.id);
      if (r.output !== null) sheet = { type: "output", name: a.name, text: r.output };
      else if (r.message) notify(r.message);
    } catch (e) {
      fail(e);
    }
  }

  /** 标签改完：列表和标签表都要跟着更新 */
  async function tagsChanged() {
    await loadAll(true);
    await loadTags();
  }

  const tagEditItem = $derived(
    tagEditId === null ? undefined : allItems.find((i) => i.id === tagEditId),
  );

  // ---------- 右键菜单 ----------

  const looksLikeJson = (c: ClipItem) => isJsonText(c.kind, c.preview);

  /**
   * 菜单条目。**出现哪些、叫什么**由 menu.ts 决定（那边是纯函数，单独有测试），
   * 这里只负责把 id 接到真正的动作上
   */
  const menuItems = $derived.by<MenuItem[]>(() => {
    const c = current;
    if (!c) return [];
    return clipMenu({
      current: c,
      pickedCount: picked.length,
      expanded: expanded.has(c.id),
      clipped: clipped.has(c.id),
      allFavorite: targets.every((t) => t.favorite),
      bothJson: picked.length === 2 && targets.every(looksLikeJson),
      isJson: looksLikeJson(c),
      actions: customActions.filter((a) => a.applies_to.includes(c.kind)),
    }).map((spec) => ({ ...spec, run: runs(c)[spec.id] ?? missing(spec.id) }));
  });

  /** 菜单 id → 真正的动作。自定义操作的 id 形如 `custom:<操作 id>` */
  function runs(c: ClipItem): Record<string, () => void> {
    const table: Record<string, () => void> = {
      paste: () => deliver(true),
      copy: () => deliver(false),
      expand: () => toggleExpand(c),
      fav: toggleFavorite,
      tags: () => (tagEditId = c.id),
      stats: async () => (sheet = { type: "stats", text: await textOf(c) }),
      json: async () => void api.jsonOpen("format", await textOf(c)),
      ocr: () => (ocrId = c.id),
      reveal: () => void api.clipReveal(c.id),
      "json-diff": async () => {
        const [x, y] = targets;
        await api.jsonOpen("diff", await textOf(x), await textOf(y));
      },
      delete: remove,
    };
    for (const a of customActions) table[`custom:${a.id}`] = () => runCustom(a, c);
    return table;
  }

  /** menu.ts 给了一条这边没接上的——真发生了要看得见，而不是点了没反应 */
  const missing = (id: string) => () => fail(`菜单项「${id}」没有对应的动作`);

  function openMenu(x: number, y: number) {
    // 估算菜单尺寸，避免超出窗口
    const h = menuItems.length * 30 + 12;
    menu = { x: Math.min(x, window.innerWidth - 236), y: Math.max(8, Math.min(y, window.innerHeight - h - 8)) };
    menuIndex = 0;
  }

  function onContextMenu(e: MouseEvent, ci: number, index: number) {
    e.preventDefault();
    const item = cols[ci].items[index];
    active = ci;
    cols[ci].cursor = index;
    if (!picked.includes(item.id)) picked = [];
    openMenu(e.clientX, e.clientY);
  }

  function openMenuAtCursor() {
    const el = lists[active]?.children[col?.cursor ?? 0] as HTMLElement | undefined;
    if (!el || !current) return;
    const r = el.getBoundingClientRect();
    openMenu(r.left + 48, r.top + Math.min(r.height, 40));
  }

  // ---------- 键盘 ----------

  function hasTextSelection(): boolean {
    if (document.activeElement === input && input.selectionStart !== input.selectionEnd) return true;
    const sel = window.getSelection();
    return !!sel && !sel.isCollapsed && sel.toString().length > 0;
  }

  function onKeydown(e: KeyboardEvent) {
    if (e.isComposing || ocrId !== null) return;
    const k = e.key;
    if (tagEditId !== null) {
      if (k === "Escape") {
        e.preventDefault();
        tagEditId = null;
        input.focus();
      }
      return;
    }
    if (menu) {
      e.preventDefault();
      if (k === "ArrowDown") menuIndex = (menuIndex + 1) % menuItems.length;
      else if (k === "ArrowUp") menuIndex = (menuIndex - 1 + menuItems.length) % menuItems.length;
      else if (k === "Enter") {
        const it = menuItems[menuIndex];
        menu = null;
        it?.run();
      }
      else if (k === "Escape" || (e.metaKey && k.toLowerCase() === "k")) menu = null;
      return;
    }
    if (bulk) {
      // 文本框里要能正常打字换行，只拦 Esc
      if (k === "Escape") {
        e.preventDefault();
        bulk = null;
        input.focus();
      }
      return;
    }
    if (sheet) {
      if (k === "Escape") {
        e.preventDefault();
        sheet = null;
      }
      return;
    }

    if (k === "ArrowDown" || (e.ctrlKey && k === "n")) {
      e.preventDefault();
      moveCursor((col?.cursor ?? 0) + 1, e.shiftKey);
    } else if (k === "ArrowUp" || (e.ctrlKey && k === "p")) {
      e.preventDefault();
      moveCursor((col?.cursor ?? 0) - 1, e.shiftKey);
    } else if (k === "Enter") {
      e.preventDefault();
      deliver(!e.metaKey);
    } else if (e.metaKey && k.toLowerCase() === "c") {
      if (hasTextSelection()) return; // 选中了文字时保留系统复制
      e.preventDefault();
      deliver(false);
    } else if (e.metaKey && /^[1-9]$/.test(k)) {
      e.preventDefault();
      const item = col?.items[Number(k) - 1];
      if (item) deliver(true, [item]);
    } else if (e.metaKey && k.toLowerCase() === "s") {
      e.preventDefault();
      toggleFavorite();
    } else if (e.metaKey && k.toLowerCase() === "e") {
      e.preventDefault();
      if (current) toggleExpand(current);
    } else if (e.metaKey && k.toLowerCase() === "k") {
      e.preventDefault();
      openMenuAtCursor();
    } else if (e.metaKey && k === "Backspace") {
      e.preventDefault();
      remove();
    } else if (k === "Tab") {
      e.preventDefault();
      if (mode === "favorite") cycleTag(e.shiftKey ? -1 : 1);
      else if (layout === "dual") switchColumn(e.shiftKey ? -1 : 1);
      else cycleFilter(e.shiftKey ? -1 : 1);
    } else if (k === "Backspace" && !query && document.activeElement === input) {
      e.preventDefault();
      onBack();
    } else if (k === "Escape") {
      e.preventDefault();
      if (picked.length) picked = [];
      else if (query) query = "";
      else api.hideLauncher();
    } else if (k.length === 1 && !e.metaKey && !e.ctrlKey && document.activeElement !== input) {
      input.focus(); // 直接打字即开始搜索
    }
  }

  onMount(() => {
    const un = listen("clipboard:changed", () => loadAll(true));
    const closeMenu = () => (menu = null);
    window.addEventListener("blur", closeMenu);
    return () => {
      un.then((f) => f());
      window.removeEventListener("blur", closeMenu);
    };
  });
</script>

<svelte:window onkeydown={onKeydown} />

{#snippet clipRow(item: ClipItem, i: number, ci: number)}
  <ClipRow
    {item}
    {maxLines}
    order={picked.indexOf(item.id)}
    cursor={ci === active && i === cols[ci].cursor}
    dimCursor={ci !== active && i === cols[ci].cursor && cols.length > 1}
    open={expanded.has(item.id)}
    full={fullText[item.id]}
    nth={ci === active && i < 9 ? i + 1 : undefined}
    onClick={(e) => onItemClick(e, ci, i)}
    onDblClick={() => deliver(true, [item])}
    onContextMenu={(e) => onContextMenu(e, ci, i)}
    onToggle={() => toggleExpand(item)}
    onClipped={(over) => setClipped(item.id, over)}
  />
{/snippet}

{#snippet column(c: Col, ci: number)}
  <section class="col" class:active={ci === active && cols.length > 1}>
    <nav class="filters">
      {#if c.key === "favorite"}
        <!-- 收藏页的标题已经在左上角那个按钮上了，这里不再重复 -->
        {#if mode !== "favorite"}<span class="col-title">★ 收藏</span>{/if}
        <button class="pill" class:on={!c.tag} onclick={() => setTag(ci, null)}>全部</button>
        {#each tags as t (t)}
          <button class="pill" class:on={c.tag === t} onclick={() => setTag(ci, c.tag === t ? null : t)}>#{t}</button>
        {/each}
      {:else}
        {#if c.key === "history"}<span class="col-title">剪贴板</span>{/if}
        {#each c.key === "history" ? HISTORY_FILTERS : SINGLE_FILTERS as [f, label] (f)}
          <button class="pill" class:on={c.filter === f} onclick={() => setFilter(ci, f)}>{label}</button>
        {/each}
        {#if c.filter === "favorite" && tags.length}
          <span class="vsep"></span>
          {#each tags as t (t)}
            <button class="pill" class:on={c.tag === t} onclick={() => setTag(ci, c.tag === t ? null : t)}>#{t}</button>
          {/each}
        {/if}
      {/if}
    </nav>
    {#if c.items.length === 0}
      <div class="empty">
        {#if query}没有匹配的记录
        {:else if c.key === "favorite" || c.filter === "favorite"}还没有收藏，右键记录选择「收藏」
        {:else}还没有剪贴板记录，复制点什么试试{/if}
      </div>
    {:else}
      <ul class="list" bind:this={lists[ci]} role="listbox" aria-multiselectable="true">
        {#each c.items as item, i (item.id)}
          {@render clipRow(item, i, ci)}
        {/each}
      </ul>
    {/if}
  </section>
{/snippet}

<div class="view">
  <div class="search">
    <button class="btn tinted" onclick={onBack} title="返回搜索（空输入时按 ⌫）">
      {mode === "favorite" ? "★ 收藏" : "剪贴板"}
    </button>
    <input
      bind:this={input}
      bind:value={query}
      placeholder={mode === "favorite"
        ? "搜索收藏的内容（图片可按识别出的文字搜索）…"
        : "搜索剪贴板历史（图片可按识别出的文字搜索）…"}
      spellcheck="false"
      autocomplete="off"
    />
    {#if mode === "favorite"}
      <!-- 维护一份清单（服务 appId、常用 SQL……）时，一条条点太慢 -->
      <button class="btn sm" onclick={() => (bulk = "favorite")} title="粘贴一份清单，一行一条">
        批量收藏
      </button>
      <button class="btn sm" onclick={() => (bulk = "delete")} title="按内容逐行删除">
        批量删除
      </button>
    {:else}
      <div class="seg" role="group" aria-label="布局">
        <button class:on={layout === "single"} onclick={() => setLayout("single")} title="单栏">单栏</button>
        <button class:on={layout === "dual"} onclick={() => setLayout("dual")} title="剪贴板 + 收藏双栏">双栏</button>
      </div>
    {/if}
  </div>

  {#if ocrId !== null}
    <OcrPanel load={() => api.clipOcr(ocrId!)} onClose={() => { ocrId = null; loadAll(true); }} />
  {:else}
    <div class="body" class:dual={layout === "dual"}>
      {#each cols as c, ci (c.key)}
        {@render column(c, ci)}
      {/each}

      {#if bulk}
        <BulkSheet
          mode={bulk}
          onClose={() => (bulk = null)}
          onDone={async () => {
            await loadAll(true);
            await loadTags();
          }}
        />
      {/if}

      {#if sheet}
        <ClipSheet {sheet} onClose={() => (sheet = null)} />
      {/if}

      {#if tagEditItem}
        <TagSheet
          item={tagEditItem}
          all={tags}
          onChanged={tagsChanged}
          onClose={() => (tagEditId = null)}
        />
      {/if}
    </div>

    <footer class="statusbar">
      {#if picked.length > 1}
        <span>已选 {picked.length} 条</span>
        <span><kbd>↩</kbd> 按顺序粘贴</span>
        <span><kbd>⌘C</kbd> 复制</span>
        <span><kbd>⌘S</kbd> 收藏</span>
        <span><kbd>⌘⌫</kbd> 删除</span>
        <span class="spacer"></span>
        <span><kbd>esc</kbd> 取消多选</span>
      {:else}
        <span><kbd>↩</kbd> 粘贴</span>
        <span><kbd>⌘C</kbd> 复制</span>
        <span><kbd>⌘E</kbd> 展开</span>
        <span><kbd>⌘K</kbd>/右键 更多操作</span>
        <span><kbd>⇧↓</kbd>/<kbd>⌘点击</kbd> 多选</span>
        <span class="spacer"></span>
        <span><kbd>tab</kbd> {mode === "favorite" ? "切换标签" : layout === "dual" ? "切换栏" : "切换类型"}</span>
      {/if}
    </footer>
  {/if}

  {#if menu}
    <ContextMenu
      items={menuItems}
      x={menu.x}
      y={menu.y}
      bind:active={menuIndex}
      onClose={() => (menu = null)}
    />
  {/if}
</div>

<style>
  .view {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    position: relative;
  }

  .search {
    height: var(--h-search);
    flex: none;
    display: flex;
    align-items: center;
    gap: var(--sp-3);
    padding: 0 var(--sp-4);
    border-bottom: 1px solid var(--border);
  }

  .search input {
    flex: 1;
    height: 100%;
    border: none;
    outline: none;
    background: transparent;
    font-size: var(--fs-xl);
    color: var(--text);
  }

  .search input::placeholder {
    color: var(--text-tertiary);
  }

  .body {
    flex: 1;
    min-height: 0;
    display: flex;
    position: relative;
  }

  .col {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }

  .body.dual .col + .col {
    border-left: 1px solid var(--border);
  }

  .filters {
    height: var(--h-bar);
    flex: none;
    display: flex;
    align-items: center;
    gap: var(--sp-1);
    padding: 0 var(--sp-3);
    border-bottom: 1px solid var(--border);
    overflow-x: auto;
    scrollbar-width: none;
  }

  .col-title {
    flex: none;
    font-size: var(--fs-md);
    font-weight: var(--fw-semibold);
    margin-right: var(--sp-2);
    color: var(--text-secondary);
  }

  .col.active .col-title {
    color: var(--accent);
  }

  .empty {
    flex: 1;
  }

  .list {
    flex: 1;
    min-height: 0;
    /* 行与行之间留一点缝（行本身是 ClipRow，间距归这个容器管） */
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

</style>
