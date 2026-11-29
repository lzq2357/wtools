<script lang="ts">
  import { onMount } from "svelte";
  import { api } from "../lib/api";
  import { smartParse } from "../lib/json/core";
  import { store } from "../lib/json/editor";
  import { closeOnEscape, onOpen } from "../lib/toolWindow";
  import Toast from "../lib/Toast.svelte";
  import FormatTab from "./FormatTab.svelte";

  type Pending = { text: string | null };

  let autoClip = $state(store.get("autoClip", "1") === "1");
  let formatTab = $state<{ load: (text: string, explicit: boolean) => void; focus: () => void }>();

  $effect(() => store.set("autoClip", autoClip ? "1" : "0"));

  /** 窗口打开 / 再次唤起时：载入传入的内容，没传就看剪贴板里是不是 JSON */
  async function loadPending(p: Pending | null) {
    let text = p?.text ?? null;
    const explicit = text != null;
    if (!explicit && autoClip) {
      const clip = await api.jsonClipboardText().catch(() => null);
      if (clip && clip.length < 10_000_000 && smartParse(clip).ok) text = clip;
    }
    if (text == null) return;
    formatTab?.load(text, explicit);
  }

  onMount(() => {
    const offOpen = onOpen<Pending>("json", loadPending);
    const offKeys = closeOnEscape("json");
    return () => {
      offOpen();
      offKeys();
    };
  });
</script>

<div class="app">
  <header class="bar">
    <strong>JSON 格式化</strong>
    <span class="spacer"></span>
    <label class="check" title="打开窗口时，如果剪贴板里是 JSON 就自动载入">
      <input type="checkbox" bind:checked={autoClip} />打开时读取剪贴板
    </label>
  </header>

  <main>
    <div class="pane">
      <FormatTab bind:this={formatTab} />
    </div>
  </main>

  <Toast />
</div>
