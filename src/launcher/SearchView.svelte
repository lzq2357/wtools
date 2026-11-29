<script lang="ts">
  import { tick, untrack } from "svelte";
  import { api, type ClipSuggestion, type Item } from "../lib/api";
  import { fail } from "../lib/feedback.svelte";
  import Icon from "../lib/Icon.svelte";
  import { searchWidth, setSize } from "./win";

  let { showSeq, resetSeq }: { showSeq: number; resetSeq: number } = $props();

  const INPUT_HEIGHT = 64;
  const ITEM_HEIGHT = 48;
  const MAX_VISIBLE = 12;
  const LIST_PADDING = 4; // 与 .list 的内边距 --sp-1 一致
  const EMPTY_HEIGHT = 44; // 「没有匹配的结果」那一行

  let query = $state("");
  let items = $state<Item[]>([]);
  let selected = $state(0);
  let input: HTMLInputElement;
  let list = $state<HTMLUListElement>();
  let seq = 0;
  // 剪贴板建议：没有输入时按剪贴板内容推荐功能
  let suggest = $state<ClipSuggestion | null>(null);
  let suggestSeq = 0;

  // 剪贴板内容挂在搜索框左边：输入时也留着，这样可以带着它去搜工具
  const payload = $derived(suggest && suggest.items.length > 0 ? suggest : null);

  /** 搜索框左边的齿轮：打开设置（Rust 那边会先收起搜索框） */
  function openSettings() {
    api.openSettings();
  }

  /** 把挂着的剪贴板内容摘掉：不想带着它搜的时候 */
  async function dropPayload() {
    if (!payload) return;
    suggest = null;
    await api.clipDropPayload();
    await tick();
    input?.focus();
  }
  /**
   * 还没输入时那一屏：当下处境的条目（如人在访达里 → 复制绝对路径）在前，
   * 设置里配的推荐在后。每次呼出都重新取——处境会变
   */
  let defaults = $state<Item[]>([]);

  /**
   * 支持 ⌘回车另开一扇的命令。清单由 Rust 给（窗口能不能多开是那边定的），
   * 这里只用来在选中行上提示一句——不提示的话这个手势没人会发现
   */
  let multi = $state(new Set<string>());
  api.multiCommands().then(
    (ids) => (multi = new Set(ids)),
    () => {},
  );

  // 输入变化时搜索；用序号丢弃过期结果。没有输入时列表就是剪贴板建议
  $effect(() => {
    const q = query;
    const s = suggest;
    const mySeq = ++seq;
    if (!q.trim()) {
      // 剪贴板建议在前（它针对你手上的内容），推荐功能在后；同一条命令不重复出现
      const seen = new Set<string>();
      items = [...(s?.items ?? []), ...defaults].filter((i) => !seen.has(i.id) && seen.add(i.id));
      selected = 0;
      return;
    }
    api.search(q).then(
      (res) => {
        if (mySeq !== seq) return;
        items = res;
        selected = 0;
      },
      (e) => {
        if (mySeq === seq) fail(e);
      },
    );
  });

  /**
   * 搜了没结果：得说一句。
   *
   * 以前这种情况列表整个不渲染，窗口缩回只剩输入框那一条——
   * 看不出是「没搜到」还是「程序卡住了」。没输入时才真的什么都不显示
   */
  const nothing = $derived(items.length === 0 && query.trim().length > 0);

  // 结果数量变化时调整窗口高度
  $effect(() => {
    const n = Math.min(items.length, MAX_VISIBLE);
    const body = n > 0 ? n * ITEM_HEIGHT + LIST_PADDING * 2 + 1 : nothing ? EMPTY_HEIGHT + 1 : 0;
    setSize(searchWidth(), INPUT_HEIGHT + body);
  });

  // 每次呼出时聚焦并全选输入框，并重新读一次剪贴板
  $effect(() => {
    void showSeq;
    input?.focus();
    // 选中上次留下的查询：接着改也行，直接打字就覆盖
    input?.select();
    const mySeq = ++suggestSeq;
    api.clipSuggest().then((s) => {
      if (mySeq === suggestSeq) suggest = s;
    });
    // 每次呼出都取一遍：设置里可能改过，人所处的位置也可能变了（就几条，不心疼）
    api.launcherItems().then((d) => {
      if (mySeq === suggestSeq) defaults = d;
    });
  });

  function reset() {
    query = "";
    items = [];
    selected = 0;
  }

  /** `fresh`：⌘回车——JSON、文本对比、工具箱已经开着一扇时，另开一扇而不是唤起它 */
  async function run(index: number, fresh = false) {
    const item = items[index];
    if (!item) return;
    try {
      await api.execute(item.id, fresh);
      // 执行完不清空：收起后的保留时间内再呼出，还是这一屏结果，
      // 方便接着对同一批结果做第二件事（到点了 Rust 会发 launcher:reset）
    } catch (e) {
      fail(e);
    }
  }

  async function select(index: number) {
    selected = index;
    await tick();
    list?.children[index]?.scrollIntoView({ block: "nearest" });
  }

  /**
   * 鼠标真的动了才接管选中。
   *
   * 上下键翻到第 13 条时列表要滚动，光标底下换了一行，浏览器会补派一次
   * mousemove——手根本没碰鼠标，选中却被拽回光标那一行，等于上下键按不动了
   */
  let pointer = { x: -1, y: -1 };
  function onMouseMove(e: MouseEvent, index: number) {
    if (e.clientX === pointer.x && e.clientY === pointer.y) return;
    pointer = { x: e.clientX, y: e.clientY };
    selected = index;
  }

  function onKeydown(e: KeyboardEvent) {
    if (e.isComposing) return; // 中文输入法选词中，不拦截
    const n = items.length;
    if (e.key === "ArrowDown" || (e.ctrlKey && e.key === "n")) {
      e.preventDefault();
      if (n) select((selected + 1) % n);
    } else if (e.key === "ArrowUp" || (e.ctrlKey && e.key === "p")) {
      e.preventDefault();
      if (n) select((selected - 1 + n) % n);
    } else if (e.key === "Enter") {
      e.preventDefault();
      run(selected, e.metaKey);
    } else if (e.key === "Backspace" && !query && payload) {
      // 输入框已经空了还按退格：把挂着的内容摘掉，和各处的标签输入框一个习惯
      e.preventDefault();
      dropPayload();
    } else if (e.key === "Escape") {
      e.preventDefault();
      if (query) reset();
      else api.hideLauncher();
    } else if (e.metaKey && /^[1-9]$/.test(e.key)) {
      e.preventDefault();
      run(Number(e.key) - 1);
    } else if (e.metaKey && e.key === ",") {
      e.preventDefault();
      api.execute("wtools:settings");
    }
  }

  // 保留现场到期：清空查询和结果。隐藏时不清——隔几秒再呼出还是上次那一屏
  $effect(() => {
    void resetSeq;
    untrack(reset);
  });
</script>

<div class="view">
  <div class="search">
    <!-- 设置入口放在这里：搜索框是最常呼出的界面，设置藏在菜单栏里反而绕。
         画的是齿轮不是放大镜——点下去打开的是设置窗口，图标得和行为对得上 -->
    <button class="search-icon" onclick={openSettings} title="设置（⌘,）" aria-label="打开设置">
      <Icon name="settings" size={18} />
    </button>
    {#if payload}
      <!-- 剪贴板内容：挂在左边，回车时作为工具的输入 -->
      <span class="payload" title={payload.preview}>
        <span class="badge">剪贴板</span>
        <span class="payload-text">{payload.preview}</span>
        <button class="drop" onclick={dropPayload} title="不用这段内容（⌫）" aria-label="移除">×</button>
      </span>
    {/if}
    <!-- svelte-ignore a11y_autofocus -->
    <input
      bind:this={input}
      bind:value={query}
      onkeydown={onKeydown}
      placeholder={payload ? "搜索要对它做什么…" : "搜索应用和命令…"}
      spellcheck="false"
      autocomplete="off"
      autofocus
    />
  </div>

  {#if items.length}
    <ul class="list" bind:this={list} role="listbox">
      {#each items as item, i (item.id)}
        <!-- 键盘操作统一由输入框处理，列表项只需响应鼠标 -->
        <!-- svelte-ignore a11y_click_events_have_key_events -->
        <li
          class="list-row"
          role="option"
          aria-selected={i === selected}
          class:selected={i === selected}
          onmousemove={(e) => onMouseMove(e, i)}
          onclick={() => run(i)}
        >
          <span class="icon">
            {#if item.icon.includes("://")}
              <img src={item.icon} alt="" width="32" height="32" draggable="false" />
            {:else}
              {item.icon}
            {/if}
          </span>
          <span class="text">
            <span class="title">{item.title}</span>
            {#if item.subtitle}<span class="subtitle">{item.subtitle}</span>{/if}
          </span>
          <!-- 只在选中行上露出来：每行都挂一个就成了噪音 -->
          {#if i === selected && multi.has(item.id)}<span class="fresh">⌘↩ 新开一扇</span>{/if}
          {#if i < 9}<kbd>⌘{i + 1}</kbd>{/if}
        </li>
      {/each}
    </ul>
  {:else if nothing}
    <div class="none">没有匹配的结果</div>
  {/if}
</div>

<style>
  .view {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }

  .search {
    height: var(--h-search);
    flex: none;
    display: flex;
    align-items: center;
    gap: var(--sp-3);
    padding: 0 var(--sp-4);
  }

  /* 按钮本体不画任何东西，点击区比图标大一圈，好点。
     图标来自 lib/Icon.svelte，跟着这里的文字颜色走 */
  .search-icon {
    flex: none;
    display: flex;
    align-items: center;
    justify-content: center;
    width: 28px;
    height: 28px;
    margin: 0 -4px;
    padding: 0;
    border: 0;
    border-radius: var(--r-md);
    background: none;
    color: var(--text-secondary);
    cursor: default;
  }

  .search-icon:hover {
    background: var(--hover);
    color: var(--text);
  }

  input {
    flex: 1;
    height: 100%;
    border: none;
    outline: none;
    background: transparent;
    font-size: var(--fs-xl);
    color: var(--text);
  }

  input::placeholder {
    color: var(--text-tertiary);
  }

  /* 剪贴板内容标签：占搜索栏左半边，最多一半宽度，长内容省略 */
  .payload {
    flex: none;
    max-width: 50%;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: var(--sp-2);
    height: var(--h-md);
    padding: 0 var(--sp-2);
    border-radius: var(--r-sm);
    background: var(--surface-2);
  }

  .drop {
    flex: none;
    width: 16px;
    height: 16px;
    padding: 0;
    border: none;
    border-radius: var(--r-full);
    background: transparent;
    color: var(--text-tertiary);
    font-size: var(--fs-md);
    line-height: 1;
    cursor: default;
  }

  .drop:hover {
    background: var(--hover);
    color: var(--text);
  }

  .payload-text {
    min-width: 0;
    font-size: var(--fs-sm);
    color: var(--text-secondary);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .list {
    flex: 1;
    border-top: 1px solid var(--border);
  }

  .fresh {
    flex: none;
    font-size: var(--fs-xs);
    color: var(--text-tertiary);
    white-space: nowrap;
  }

  .none {
    flex: 1;
    display: flex;
    align-items: center;
    padding: 0 var(--sp-4);
    border-top: 1px solid var(--border);
    font-size: var(--fs-md);
    color: var(--text-tertiary);
  }

  .list-row {
    height: 48px;
  }

  .icon {
    width: 32px;
    height: 32px;
    font-size: var(--fs-xl);
    line-height: 32px;
    text-align: center;
    flex: none;
  }

  .icon img {
    display: block;
    width: 32px;
    height: 32px;
  }

  .text {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: baseline;
    gap: var(--sp-3);
  }

  .title {
    font-size: var(--fs-lg);
    white-space: nowrap;
  }

  .subtitle {
    font-size: var(--fs-sm);
    color: var(--text-secondary);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
</style>
