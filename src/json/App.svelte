<script lang="ts">
  import { onMount, tick, type Component } from "svelte";
  import { api, type JsonMode } from "../lib/api";
  import { smartParse } from "./core";
  import { store } from "./editor";
  import { closeOnEscape, onOpen } from "../lib/toolWindow";
  import Toast from "../lib/Toast.svelte";
  import FormatTab from "./FormatTab.svelte";

  type TabApi = { load: (text: string, explicit: boolean, right?: string | null) => void; focus: () => void };
  type TabProps = Record<string, never>;

  type Pending = { mode: JsonMode; text: string | null; right: string | null };

  let mode = $state<JsonMode>(store.get("mode") === "diff" ? "diff" : "format");
  let autoClip = $state(store.get("autoClip", "1") === "1");
  // 对比页按需加载（含 diff 算法），格式化页打开更快
  let DiffTab = $state<Component<TabProps, TabApi> | null>(null);
  let formatTab = $state<TabApi>();
  let diffTab = $state<TabApi>();

  $effect(() => store.set("mode", mode));
  $effect(() => store.set("autoClip", autoClip ? "1" : "0"));

  async function switchTo(m: JsonMode) {
    mode = m;
    if (m === "diff" && !DiffTab) DiffTab = (await import("./DiffTab.svelte")).default as unknown as Component<TabProps, TabApi>;
    await tick();
    (m === "diff" ? diffTab : formatTab)?.focus();
  }

  /** 窗口打开 / 再次唤起时：切到指定页签，载入传入的内容或剪贴板里的 JSON */
  async function loadPending(p: Pending | null) {
    if (p) await switchTo(p.mode);
    else if (mode === "diff") await switchTo("diff");
    let text = p?.text ?? null;
    const explicit = text != null;
    if (!explicit && autoClip) {
      const clip = await api.jsonClipboardText().catch(() => null);
      if (clip && clip.length < 10_000_000 && smartParse(clip).ok) text = clip;
    }
    if (text == null) return;
    (mode === "diff" ? diffTab : formatTab)?.load(text, explicit, p?.right);
  }

  /** ⌘1 / ⌘2 切页签；Esc 与 ⌘W 由通用的关窗处理负责 */
  function onKey(e: KeyboardEvent) {
    if (!e.metaKey || e.shiftKey || e.altKey) return;
    if (e.key === "1" || e.key === "2") {
      e.preventDefault();
      switchTo(e.key === "1" ? "format" : "diff");
    }
  }

  onMount(() => {
    const offOpen = onOpen<Pending>("json", loadPending);
    const offKeys = closeOnEscape("json", onKey);
    return () => {
      offOpen();
      offKeys();
    };
  });
</script>

<div class="app">
  <header class="bar">
    <div class="seg">
      <button class:on={mode === "format"} onclick={() => switchTo("format")} title="⌘1">格式化 / 转义</button>
      <button class:on={mode === "diff"} onclick={() => switchTo("diff")} title="⌘2">对比</button>
    </div>
    <span class="spacer"></span>
    <label class="check" title="打开窗口时，如果剪贴板里是 JSON 就自动载入">
      <input type="checkbox" bind:checked={autoClip} />打开时读取剪贴板
    </label>
  </header>

  <main>
    <div class="pane" class:hidden={mode !== "format"}>
      <FormatTab bind:this={formatTab} />
    </div>
    {#if DiffTab}
      <div class="pane" class:hidden={mode !== "diff"}>
        <DiffTab bind:this={diffTab} />
      </div>
    {/if}
  </main>

  <Toast />
</div>
