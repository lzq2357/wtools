<script lang="ts">
  import * as select from "./selection";
  import { listen } from "@tauri-apps/api/event";
  import { onMount, tick, untrack } from "svelte";
  import { api, type ClipFilter, type ClipItem, type CustomAction, type TagCount } from "../lib/api";
  import { fail, notify } from "../lib/feedback.svelte";
  import ContextMenu, { type MenuItem } from "../lib/ContextMenu.svelte";
  import { clipMenu, looksLikeJson as isJsonText } from "./menu";
  import OcrPanel from "../lib/OcrPanel.svelte";
  import ClipRow from "./ClipRow.svelte";
  import BulkSheet from "./BulkSheet.svelte";
  import ClipSheet, { type SheetKind } from "./ClipSheet.svelte";
  import TagSheet from "./TagSheet.svelte";
  import SnippetSheet from "./SnippetSheet.svelte";

  /** history = 剪贴板历史；favorite = 单独的收藏页（同一套列表，只看收藏） */
  type Mode = "history" | "favorite";
  let {
    showSeq,
    mode = "history",
  }: { showSeq: number; mode?: Mode } = $props();

  /** 剪贴板页的类型筛选。收藏不在这儿——它是独立功能，有自己的一页 */
  const FILTERS: [ClipFilter, string][] = [
    ["all", "全部"],
    ["text", "文本"],
    ["image", "图片"],
    ["files", "文件"],
  ];

  let maxLines = $state(4);
  /** 当前这一栏。两页都是单栏：剪贴板只看历史，收藏只看收藏 */
  let col = $state<{ filter: ClipFilter; tag: string | null; items: ClipItem[]; cursor: number }>({
    filter: "all",
    tag: null,
    items: [],
    cursor: 0,
  });
  let query = $state("");
  /** 已有标签（带条数）：筛选栏用名字，编辑弹窗按条数把常用的排前面 */
  let tagCounts = $state<TagCount[]>([]);
  const tags = $derived(tagCounts.map((t) => t.name));
  /** 多选：按选择顺序记录 id */
  let picked = $state<number[]>([]);
  let expanded = $state<Set<number>>(new Set());
  /** 被行数截断、需要显示「展开」的记录 */
  let clipped = $state<Set<number>>(new Set());
  let fullText = $state<Record<number, string>>({});
  let customActions = $state<CustomAction[]>([]);
  let ocrId = $state<number | null>(null);
  let sheet = $state<SheetKind | null>(null);
  let menu = $state<{ x: number; y: number } | null>(null);
  let menuIndex = $state(0);
  let tagEditId = $state<number | null>(null);
  /** 新建 / 编辑收藏的弹窗。`item` 为 null 是新建 */
  let editing = $state<{ item: ClipItem | null } | null>(null);
  /** 批量导入（只在收藏页给）：粘一份现成的清单进来，不用一条条复制 */
  let bulk = $state(false);
  /** 挑选模式（只在收藏页给）：点一下就勾上，选完一起删。
      平时的多选要按住 ⌘ 或 ⇧，一次要删十几条时很别扭 */
  let picking = $state(false);
  let input: HTMLInputElement;
  let list = $state<HTMLUListElement>();
  let loadSeq = 0;

  const current = $derived(col.items[col.cursor]);
  const allItems = $derived(col.items);
  const pickedItems = $derived(
    picked.map((id) => allItems.find((i) => i.id === id)).filter((i): i is ClipItem => !!i),
  );
  /** 当前要操作的记录：多选时为所选（按选择顺序），否则为光标所在项 */
  const targets = $derived(picked.length ? pickedItems : current ? [current] : []);

  async function loadAll(keep = false) {
    const mySeq = ++loadSeq;
    const res = await api.clipList(query, col.filter, mode === "favorite" ? col.tag : null);
    if (mySeq !== loadSeq) return;
    const prevId = col.items[col.cursor]?.id;
    const idx = keep ? res.findIndex((it) => it.id === prevId) : -1;
    col.items = res;
    col.cursor = idx >= 0 ? idx : 0;
    const ids = new Set(res.map((i) => i.id));
    picked = picked.filter((id) => ids.has(id));
  }

  async function loadTags() {
    tagCounts = await api.clipTagCounts();
    if (col.tag && !tags.includes(col.tag)) col.tag = null;
  }

  // 搜索词变化：所有栏一起筛选
  $effect(() => {
    void query;
    untrack(() => {
      picked = [];
      loadAll();
    });
  });

  /** 换页（剪贴板 ⇄ 收藏）时重来一遍：两页看的是不同的东西，行数上限也各配各的。
      组件是同一个实例——按快捷键在两页之间跳时只有 mode 变，别的状态都还在 */
  $effect(() => {
    const m = mode;
    untrack(async () => {
      col = { filter: m === "favorite" ? "favorite" : "all", tag: null, items: [], cursor: 0 };
      picked = [];
      maxLines =
        m === "favorite"
          ? (await api.getFavoritesSettings()).max_lines
          : (await api.getClipboardSettings()).max_lines;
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

  // ---------- 选择 ----------

  async function moveCursor(index: number, extend: boolean) {
    if (!col.items.length) return;
    index = Math.max(0, Math.min(index, col.items.length - 1));
    if (extend && current) {
      picked = select.extend(picked, current.id, col.items[index]?.id);
    } else if (!extend) {
      picked = [];
    }
    col.cursor = index;
    await tick();
    list?.children[index]?.scrollIntoView({ block: "nearest" });
  }

  function onItemClick(e: MouseEvent, index: number) {
    const item = col.items[index];
    const prev = current;
    // 三条多选规则在 selection.ts（有测试）
    if (picking) {
      col.cursor = index;
      picked = select.toggle(picked, item.id);
      return;
    }
    if (e.metaKey) {
      picked = select.toggle(picked, item.id, prev?.id);
    } else if (e.shiftKey && prev) {
      picked = select.range(
        picked,
        col.items.map((i) => i.id),
        col.cursor,
        index,
      );
    } else {
      picked = [];
    }
    col.cursor = index;
  }

  /** 剪贴板页按 tab 轮换类型：全部 → 文本 → 图片 → 文件 */
  function cycleFilter(dir: number) {
    const i = FILTERS.findIndex(([f]) => f === col.filter);
    setFilter(FILTERS[(i + dir + FILTERS.length) % FILTERS.length][0]);
  }

  /** 收藏页按 tab 轮换标签：全部 → #标签1 → #标签2 → … */
  function cycleTag(dir: number) {
    if (tags.length === 0) return;
    const ring: (string | null)[] = [null, ...tags];
    const i = ring.indexOf(col.tag);
    setTag(ring[(i + dir + ring.length) % ring.length]);
  }

  function setFilter(f: ClipFilter) {
    col.filter = f;
    col.tag = null;
    loadAll();
  }

  function setTag(t: string | null) {
    col.tag = t;
    loadAll();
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
    // 收藏里的文件条目存的就是个路径，要的是「跳过去」而不是把文件粘出来
    if (mode === "favorite" && list.length === 1 && list[0].kind === "files") {
      try {
        await api.clipReveal(list[0].id);
        await api.hideLauncher();
      } catch (e) {
        fail(e);
      }
      return;
    }
    try {
      await api.clipPaste(
        list.map((i) => i.id),
        paste,
      );
    } catch (e) {
      fail(e);
    }
  }

  /** 不传就对当前选中的那些操作；行上那颗星只管它自己那一条 */
  async function toggleFavorite(list: ClipItem[] = targets) {
    if (!list.length) return;
    const fav = !list.every((t) => t.favorite);
    await api.clipFavorite(
      list.map((t) => t.id),
      fav,
    );
    await loadAll(true);
    await loadTags();
  }

  /** 挑选模式里的删除：删完退出挑选，省得还要再点一下「取消」 */
  async function removePicked() {
    if (!picked.length) return;
    await remove();
    picking = false;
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
      edit: () => (editing = { item: c }),
      stats: async () => (sheet = { type: "stats", text: await textOf(c) }),
      json: async () => void api.jsonOpen(await textOf(c)),
      ocr: () => (ocrId = c.id),
      reveal: () => void api.clipReveal(c.id),
      "json-diff": async () => {
        const [x, y] = targets;
        await api.diffOpen(await textOf(x), await textOf(y));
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

  function onContextMenu(e: MouseEvent, index: number) {
    e.preventDefault();
    const item = col.items[index];
    col.cursor = index;
    if (!picked.includes(item.id)) picked = [];
    openMenu(e.clientX, e.clientY);
  }

  function openMenuAtCursor() {
    const el = list?.children[col.cursor] as HTMLElement | undefined;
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
    // 弹窗开着时列表的按键一概不处理（Esc 由弹窗自己在捕获阶段拦掉）
    if (tagEditId !== null || bulk || sheet || editing) return;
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

    if (k === "ArrowDown" || (e.ctrlKey && k === "n")) {
      e.preventDefault();
      moveCursor(col.cursor + 1, e.shiftKey);
    } else if (k === "ArrowUp" || (e.ctrlKey && k === "p")) {
      e.preventDefault();
      moveCursor(col.cursor - 1, e.shiftKey);
    } else if (k === "Enter") {
      e.preventDefault();
      deliver(!e.metaKey);
    } else if (e.metaKey && k.toLowerCase() === "c") {
      if (hasTextSelection()) return; // 选中了文字时保留系统复制
      e.preventDefault();
      deliver(false);
    } else if (e.metaKey && /^[1-9]$/.test(k)) {
      e.preventDefault();
      const item = col.items[Number(k) - 1];
      if (item) deliver(true, [item]);
    } else if (e.metaKey && k.toLowerCase() === "a") {
      // 全选这一屏：挑出要删的那几条时，常常是「除了几条都要」
      if (document.activeElement === input && input.value) return; // 输入框里就是选中文字
      e.preventDefault();
      picked = col.items.map((i) => i.id);
    } else if (e.metaKey && k.toLowerCase() === "n" && mode === "favorite") {
      e.preventDefault();
      editing = { item: null };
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
      else cycleFilter(e.shiftKey ? -1 : 1);
    } else if (k === "Escape") {
      e.preventDefault();
      // 挑选模式先退出来，不然 Esc 会直接把整个窗口收了
      if (picking) {
        picking = false;
        picked = [];
      } else if (picked.length) picked = [];
      else if (query) query = "";
      else api.hideLauncher();
    } else if (k.length === 1 && !e.metaKey && !e.ctrlKey && document.activeElement !== input) {
      input.focus(); // 直接打字即开始搜索
    }
  }

  onMount(() => {
    // 自定义操作和标签只在打开面板时读一次；列表本身由上面按模式加载
    api.getClipboardSettings().then((c) => (customActions = c.actions), fail);
    loadTags().catch(fail);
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

<div class="view">
  <div class="search">
    <!-- 不是按钮了：这块面板只干这一件事，没有「返回搜索」可回。顺便当拖动把手 -->
    <span class="what" data-tauri-drag-region>{mode === "favorite" ? "★ 收藏" : "剪贴板"}</span>
    <input
      bind:this={input}
      bind:value={query}
      placeholder={mode === "favorite"
        ? "搜索收藏的内容（图片可按识别出的文字搜索）…"
        : "搜索剪贴板历史（图片可按识别出的文字搜索）…"}
      spellcheck="false"
      autocomplete="off"
    />
    {#if picking}
      <!-- 挑选模式：点行勾选，选完一起删 -->
      <span class="hint">点行勾选 · 已选 {picked.length} 条</span>
      <button class="btn sm" onclick={() => (picked = picked.length === col.items.length ? [] : col.items.map((i) => i.id))}>
        {picked.length === col.items.length && col.items.length ? "全不选" : "全选"}
      </button>
      <button class="btn sm" onclick={() => { picking = false; picked = []; }}>取消</button>
      <button class="btn sm danger" disabled={!picked.length} onclick={removePicked}>
        删除选中的 {picked.length} 条
      </button>
    {:else if targets.length > 1 || picked.length}
      <!-- 选中了几条：直接对这几条动手，不用去菜单里找 -->
      <span class="hint">已选 {targets.length} 条</span>
      <button class="btn sm" onclick={() => toggleFavorite()}>
        {targets.every((t) => t.favorite) ? "取消收藏" : "★ 收藏"}
      </button>
      <button class="btn sm danger" onclick={remove} title="⌘⌫">删除</button>
    {:else if mode === "favorite"}
      <!-- 维护一份清单（服务 appId、常用 SQL……）时，一条条复制太慢 -->
      <button class="btn sm" onclick={() => (editing = { item: null })} title="手写一条，可以起名字、带占位符（⌘N）">
        新建
      </button>
      <button class="btn sm" onclick={() => (bulk = true)} title="粘贴一份清单，一行一条">
        批量导入
      </button>
      <button class="btn sm" onclick={() => { picking = true; picked = []; }} title="点行勾选，选完一起删">
        批量删除
      </button>
    {:else}
      <button
        class="btn sm"
        onclick={() => toggleFavorite()}
        disabled={!targets.length}
        title="把选中的内容加入收藏（⌘S）"
      >
        {targets.length && targets.every((t) => t.favorite) ? "取消收藏" : "★ 收藏"}
      </button>
    {/if}
  </div>

  {#if ocrId !== null}
    <OcrPanel load={() => api.clipOcr(ocrId!)} onClose={() => { ocrId = null; loadAll(true); }} />
  {:else}
    <div class="body">
      <section class="col">
        <!-- 这块面板现在会一直留在屏上（不再一失焦就收），得能拖到一边去：
             标签栏和底栏的空白处都能拖 -->
        <nav class="filters" data-tauri-drag-region>
          {#if mode === "favorite"}
            <button class="pill" class:on={!col.tag} onclick={() => setTag(null)}>全部</button>
            {#each tags as t (t)}
              <button class="pill" class:on={col.tag === t} onclick={() => setTag(col.tag === t ? null : t)}>
                #{t}
              </button>
            {/each}
          {:else}
            {#each FILTERS as [f, label] (f)}
              <button class="pill" class:on={col.filter === f} onclick={() => setFilter(f)}>{label}</button>
            {/each}
          {/if}
        </nav>
        {#if col.items.length === 0}
          <div class="empty">
            {#if query}没有匹配的记录
            {:else if mode === "favorite"}还没有收藏。在剪贴板里选中内容按 ⌘S，或按 ⌘N 手写一条
            {:else}还没有剪贴板记录，复制点什么试试{/if}
          </div>
        {:else}
          <ul class="list" bind:this={list} role="listbox" aria-multiselectable="true">
            {#each col.items as item, i (item.id)}
              <ClipRow
                {item}
                {maxLines}
                order={picked.indexOf(item.id)}
                cursor={i === col.cursor}
                {picking}
                open={expanded.has(item.id)}
                full={fullText[item.id]}
                nth={i < 9 ? i + 1 : undefined}
                onClick={(e) => onItemClick(e, i)}
                onFavorite={() => toggleFavorite([item])}
                onDblClick={() => deliver(true, [item])}
                onContextMenu={(e) => onContextMenu(e, i)}
                onToggle={() => toggleExpand(item)}
                onClipped={(over) => setClipped(item.id, over)}
              />
            {/each}
          </ul>
        {/if}
      </section>

      {#if bulk}
        <BulkSheet
          tags={tagCounts}
          onClose={() => {
            bulk = false;
            input.focus();
          }}
          onDone={async () => {
            await loadAll(true);
            await loadTags();
          }}
        />
      {/if}

      {#if sheet}
        <ClipSheet {sheet} onClose={() => (sheet = null)} />
      {/if}

      {#if editing}
        <SnippetSheet
          item={editing.item}
          onClose={() => {
            editing = null;
            input.focus();
          }}
          onSaved={(id) => {
            // 正文可能改了：展开时缓存的全文作废，下次重新取
            const { [id]: _, ...rest } = fullText;
            fullText = rest;
            loadAll(true);
          }}
        />
      {/if}

      {#if tagEditItem}
        <TagSheet
          item={tagEditItem}
          all={tagCounts}
          onChanged={tagsChanged}
          onClose={() => {
            tagEditId = null;
            input.focus();
          }}
        />
      {/if}
    </div>

    <footer class="statusbar" data-tauri-drag-region>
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
        <span><kbd>⌘A</kbd> 全选</span>
        {#if mode === "favorite"}<span><kbd>⌘N</kbd> 新建</span>{/if}
        <span class="spacer" data-tauri-drag-region></span>
        <span><kbd>esc</kbd> 收起</span>
        <span><kbd>tab</kbd> {mode === "favorite" ? "切换标签" : "切换类型"}</span>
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

  /* 面板左上角的名字：淡强调色的小标签，也是拖动把手 */
  .what {
    flex: none;
    padding: var(--sp-1) var(--sp-2);
    border-radius: var(--r-sm);
    background: var(--selected);
    color: var(--accent);
    font-size: var(--fs-md);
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
