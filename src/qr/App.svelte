<script lang="ts">
  import { onMount, tick } from "svelte";
  import { api } from "../lib/api";
  import { closeOnEscape, onOpen } from "../lib/toolWindow";
  import Toast from "../lib/Toast.svelte";
  import { fail, notify } from "../lib/feedback.svelte";

  /** 复制出去的位图边长 */
  const EXPORT_SIZE = 720;

  type Tab = "make" | "decode";

  let tab = $state<Tab>("make");
  let text = $state("");
  let svg = $state("");
  let error = $state("");
  let found = $state<string[]>([]);
  let decoding = $state(false);
  let box = $state<HTMLTextAreaElement>();
  let seq = 0;

  // 边打边生成；用序号丢弃过期结果
  $effect(() => {
    const value = text;
    const mine = ++seq;
    api
      .qrSvg(value)
      .then((s) => {
        if (mine !== seq) return;
        svg = s;
        error = "";
      })
      .catch((e) => {
        if (mine !== seq) return;
        svg = "";
        error = String(e);
      });
  });

  async function copyImage() {
    if (!svg) return;
    try {
      await api.qrCopyPng(await toPng());
      notify("二维码图片已复制");
    } catch (e) {
      fail(e);
    }
  }

  async function copyText(value: string) {
    try {
      await api.clipPasteText(value, false);
      notify("已复制");
    } catch (e) {
      fail(e);
    }
  }

  /** 把 SVG 画成固定边长的 PNG，返回 base64（不含 data: 前缀） */
  function toPng(): Promise<string> {
    return new Promise((resolve, reject) => {
      const img = new Image();
      img.onload = () => {
        const canvas = document.createElement("canvas");
        canvas.width = EXPORT_SIZE;
        canvas.height = EXPORT_SIZE;
        const ctx = canvas.getContext("2d");
        if (!ctx) return reject(new Error("无法创建画布"));
        // 二维码是黑白图，用最近邻放大才不会糊
        ctx.imageSmoothingEnabled = false;
        ctx.fillStyle = "#fff";
        ctx.fillRect(0, 0, EXPORT_SIZE, EXPORT_SIZE);
        ctx.drawImage(img, 0, 0, EXPORT_SIZE, EXPORT_SIZE);
        resolve(canvas.toDataURL("image/png").split(",")[1]);
      };
      img.onerror = () => reject(new Error("二维码渲染失败"));
      img.src = `data:image/svg+xml;base64,${btoa(unescape(encodeURIComponent(svg)))}`;
    });
  }

  async function decodeFrom(source: "clipboard" | "file") {
    decoding = true;
    error = "";
    try {
      const r = source === "clipboard" ? await api.qrDecodeClipboard() : await api.qrDecodeFile();
      // 选图片时用户可能取消
      if (r === null) return;
      found = r;
      if (r.length === 0) error = "图片里没有找到二维码";
    } catch (e) {
      found = [];
      error = String(e);
    } finally {
      decoding = false;
    }
  }

  async function switchTo(next: Tab) {
    tab = next;
    error = "";
    if (next === "make") {
      await tick();
      box?.focus();
    }
  }

  /** 把识别出的内容拿去生成二维码 */
  async function reuse(value: string) {
    text = value;
    await switchTo("make");
  }

  async function take(p: { tab: string; text: string } | null) {
    if (!p) return;
    tab = p.tab === "decode" ? "decode" : "make";
    if (tab !== "make") {
      // 从搜索框进来识别，多半就是为了剪贴板里那张图
      decodeFrom("clipboard");
      return;
    }
    // 带了内容才替换。剪贴板里没文本时也会走到这儿（开个空窗让人自己打），
    // 这时别把窗口里已经打了一半的东西冲掉
    if (p.text) text = p.text;
    await tick();
    box?.focus();
    if (p.text) box?.select();
  }

  /** ⌘1 / ⌘2 切页签，和工具箱一个手势；其余交给通用的关窗处理 */
  function onKey(e: KeyboardEvent) {
    if (!e.metaKey || (e.key !== "1" && e.key !== "2")) return;
    e.preventDefault();
    switchTo(e.key === "1" ? "make" : "decode");
  }

  onMount(() => {
    const offOpen = onOpen<{ tab: string; text: string }>("qr", take);
    const offKeys = closeOnEscape("qr", onKey);
    return () => {
      offOpen();
      offKeys();
    };
  });
</script>

<main class="window pad">
  <nav class="seg">
    <button class:on={tab === "make"} onclick={() => switchTo("make")} title="⌘1">生成</button>
    <button class:on={tab === "decode"} onclick={() => switchTo("decode")} title="⌘2">识别</button>
  </nav>

  {#if tab === "make"}
    <textarea
      class="input source"
      bind:this={box}
      bind:value={text}
      placeholder="要做成二维码的文本或链接"
      spellcheck="false"
    ></textarea>

    <div class="stage">
      {#if svg}
        <!-- svg 由 Rust 的 qrcode 生成，内容可控 -->
        <div class="code">{@html svg}</div>
      {:else if error}
        <p class="err">{error}</p>
      {:else}
        <p class="empty">在上面输入内容</p>
      {/if}
    </div>

    <div class="actions">
      <span class="spacer"></span>
      <button class="btn" onclick={() => copyText(text)} disabled={!text.trim()}>复制内容</button>
      <button class="btn primary" onclick={copyImage} disabled={!svg}>复制图片</button>
    </div>
  {:else}
    <div class="actions">
      <button class="btn primary" onclick={() => decodeFrom("clipboard")} disabled={decoding}>
        识别剪贴板里的图片
      </button>
      <button class="btn" onclick={() => decodeFrom("file")} disabled={decoding}>选择图片…</button>
    </div>

    <div class="stage results">
      {#if decoding}
        <p class="empty">识别中…</p>
      {:else if error}
        <p class="err">{error}</p>
      {:else if found.length === 0}
        <p class="empty">截图或复制一张带二维码的图片，然后点上面的按钮</p>
      {:else}
        {#each found as value, i (value + i)}
          <div class="row">
            <span class="value">{value}</span>
            <button class="btn sm" onclick={() => reuse(value)} title="用这段内容重新生成二维码">
              去生成
            </button>
            <button class="btn sm primary" onclick={() => copyText(value)}>复制</button>
          </div>
        {/each}
      {/if}
    </div>
  {/if}

  <Toast />
</main>

<style>
  .seg {
    flex: none;
    align-self: flex-start;
  }

  .source {
    flex: none;
    height: 4.5em;
    resize: none;
  }

  .stage {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: var(--sp-3);
    overflow-y: auto;
  }

  .results {
    align-items: stretch;
    justify-content: flex-start;
    border-radius: var(--r-lg);
    background: var(--surface);
  }

  .code {
    padding: var(--sp-3);
    border-radius: var(--r-lg);
    background: #fff;
    line-height: 0;
  }

  .code :global(svg) {
    display: block;
    width: 240px;
    height: 240px;
    /* 二维码放大时必须保持硬边 */
    image-rendering: pixelated;
  }

  /* 按钮行，不是窗口标题栏——别用 .bar，那个带下边框和自己的内边距 */
  .actions {
    flex: none;
    display: flex;
    align-items: center;
    gap: var(--sp-2);
  }

  .row {
    display: flex;
    align-items: center;
    gap: var(--sp-3);
    padding: var(--sp-2) var(--sp-3);
    border-bottom: 1px solid var(--border);
  }

  .row:last-child {
    border-bottom: none;
  }

  .value {
    flex: 1;
    min-width: 0;
    font-family: var(--font-mono);
    font-size: var(--fs-md);
    overflow-wrap: anywhere;
  }
</style>
