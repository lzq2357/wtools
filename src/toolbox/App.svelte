<script lang="ts">
  import { onMount, tick } from "svelte";
  import { api, type ToolboxRow } from "../lib/api";
  import { closeOnEscape, onOpen } from "../lib/toolWindow";
  import Toast from "../lib/Toast.svelte";
  import { fail, notify } from "../lib/feedback.svelte";

  const TABS = [
    { id: "base64", name: "Base64", placeholder: "要编码的文本，或要解码的 Base64 串" },
    { id: "url", name: "URL", placeholder: "要编码的文本，或含 %XX 的串" },
    { id: "unicode", name: "Unicode", placeholder: "要转义的文本，或含 \\uXXXX 的串" },
    { id: "uuid", name: "UUID", placeholder: "留空生成一个；填 2-100 的数字生成多个" },
    { id: "time", name: "时间戳", placeholder: "留空看当前时间；填时间戳或日期做互转" },
    { id: "rsa", name: "RSA 解密", placeholder: "粘贴密文（Base64），用设置里的私钥逐个尝试" },
  ] as const;

  type Tab = (typeof TABS)[number]["id"];

  let tab = $state<Tab>("base64");
  let input = $state("");
  let rows = $state<ToolboxRow[]>([]);
  let box = $state<HTMLTextAreaElement>();
  let seq = 0;

  const current = $derived(TABS.find((t) => t.id === tab)!);

  // 页签或输入变化就重算；用序号丢弃过期结果
  $effect(() => {
    const [t, text] = [tab, input];
    const mine = ++seq;
    api.toolboxConvert(t, text).then(
      (r) => {
        if (mine === seq) rows = r;
      },
      (e) => {
        if (mine === seq) fail(e);
      },
    );
  });

  async function copy(row: ToolboxRow) {
    try {
      await api.toolboxCopy(row.value);
      notify("已复制");
    } catch (e) {
      fail(e);
    }
  }

  async function paste() {
    try {
      input = await api.toolboxClipboard();
      await tick();
      box?.focus();
    } catch (e) {
      fail(e);
    }
  }

  async function clear() {
    input = "";
    await tick();
    box?.focus();
  }

  /** 把某条结果填回输入框，接着往下转换（解码完再解一层这种） */
  async function feedBack(row: ToolboxRow) {
    input = row.value;
    await tick();
    box?.focus();
  }

  async function switchTo(next: Tab) {
    tab = next;
    await tick();
    box?.focus();
  }

  async function take(p: { tab: string; text: string } | null) {
    if (!p) return;
    if (TABS.some((t) => t.id === p.tab)) tab = p.tab as Tab;
    input = p.text;
    await tick();
    box?.focus();
    box?.select();
  }

  /** ⌘1…⌘6 切页签，其余交给通用的关窗处理 */
  function onKey(e: KeyboardEvent) {
    if (e.metaKey && /^[1-6]$/.test(e.key)) {
      e.preventDefault();
      const next = TABS[Number(e.key) - 1];
      if (next) switchTo(next.id);
    }
  }

  onMount(() => {
    const offOpen = onOpen<{ tab: string; text: string }>("toolbox", take);
    const offKeys = closeOnEscape("toolbox", onKey);
    return () => {
      offOpen();
      offKeys();
    };
  });
</script>

<main>
  <nav class="seg">
    {#each TABS as t (t.id)}
      <button class:on={tab === t.id} onclick={() => switchTo(t.id)}>{t.name}</button>
    {/each}
  </nav>

  <section class="pane">
    <div class="pane-head">
      <span class="pane-title">输入</span>
      <span class="spacer"></span>
      <button class="btn sm" onclick={paste}>粘贴</button>
      <button class="btn sm" onclick={clear} disabled={!input}>清空</button>
    </div>
    <textarea
      class="box"
      bind:this={box}
      bind:value={input}
      placeholder={current.placeholder}
      spellcheck="false"
    ></textarea>
  </section>

  <section class="pane grow">
    <div class="pane-head">
      <span class="pane-title">输出</span>
      {#if rows.length > 1}<span class="hint">{rows.length} 条</span>{/if}
    </div>
    <div class="results">
      {#if rows.length === 0}
        <p class="empty">{input.trim() ? "没有可用的结果" : "在上面输入内容"}</p>
      {:else}
        {#each rows as row, i (row.label + i)}
          <div class="card" class:plain={!row.copyable}>
            <div class="card-head">
              <span class="label">{row.label}</span>
              <span class="spacer"></span>
              {#if row.copyable}
                <button class="btn sm" onclick={() => feedBack(row)} title="把这条结果填回输入框">
                  接着转
                </button>
                <button class="btn sm primary" onclick={() => copy(row)}>复制</button>
              {/if}
            </div>
            <!-- 结果可以直接选中：有时只想取其中一段 -->
            <div class="value">{row.value}</div>
          </div>
        {/each}
      {/if}
    </div>
  </section>

  <Toast />
</main>

<style>
  main {
    height: 100vh;
    display: flex;
    flex-direction: column;
    gap: var(--sp-3);
    padding: var(--sp-4);
    background: var(--bg);
  }

  .seg {
    flex: none;
    align-self: flex-start;
  }

  /* 输入和输出各是一块，有自己的标题栏，一眼能分清哪边是哪边 */
  .pane {
    flex: none;
    display: flex;
    flex-direction: column;
    min-height: 0;
  }

  .pane.grow {
    flex: 1;
  }

  .pane-head {
    flex: none;
    display: flex;
    align-items: center;
    gap: var(--sp-2);
    height: var(--h-sm);
    margin-bottom: var(--sp-1);
  }

  .pane-title {
    font-size: var(--fs-sm);
    font-weight: var(--fw-medium);
    color: var(--text-secondary);
  }

  .box {
    flex: none;
    height: 6em;
    resize: none;
    padding: var(--sp-2) var(--sp-3);
    border: 1px solid var(--border-strong);
    border-radius: var(--r-md);
    background: var(--surface);
    color: var(--text);
    font-family: var(--font-mono);
    font-size: var(--fs-md);
    line-height: 1.6;
  }

  .box:focus {
    outline: none;
    box-shadow: var(--focus-ring);
  }

  .results {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: var(--sp-2);
  }

  /* 结果卡片比设置页的卡片紧凑：这里只调内边距，外观仍来自 components.css */
  .card {
    flex: none;
    padding: var(--sp-2) var(--sp-3);
  }

  .card-head {
    display: flex;
    align-items: center;
    gap: var(--sp-2);
    margin-bottom: var(--sp-1);
  }

  .label {
    font-size: var(--fs-sm);
    color: var(--text-secondary);
  }

  .value {
    font-family: var(--font-mono);
    font-size: var(--fs-md);
    line-height: 1.6;
    /* 结果可能很长：换行显示、可选中，但别把卡片撑到看不见下一条 */
    overflow-wrap: anywhere;
    white-space: pre-wrap;
    user-select: text;
    max-height: 10em;
    overflow-y: auto;
  }

  /* 说明性的那种（比如 RSA 没解开的原因）不用等宽字体 */
  .card.plain .value {
    font-family: inherit;
    color: var(--text-secondary);
  }
</style>
