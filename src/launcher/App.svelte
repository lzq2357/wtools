<script lang="ts">
  import { listen } from "@tauri-apps/api/event";
  import { onMount } from "svelte";
  import { api } from "../lib/api";
  import Toast from "../lib/Toast.svelte";
  import ClipboardView from "../clipboard/ClipboardView.svelte";
  import SearchView from "./SearchView.svelte";
  import { maxHeight, refreshMetrics, setSize, widthOf } from "./win";

  type View = "search" | "clipboard" | "favorites";

  let view = $state<View>("search");
  // 每次呼出递增，视图据此重新聚焦输入框
  let showSeq = $state(0);
  // 「保留现场」到期时递增，视图据此清空查询和选择。
  // 到期的判定在 Rust（见 window.rs 的 schedule_reset）：窗口隐藏时
  // WKWebView 会压制前端计时器，放这边会拖到下次显示才清，正好闪一下旧内容
  let resetSeq = $state(0);

  const inClipboard = $derived(view === "clipboard" || view === "favorites");

  function switchTo(next: View) {
    view = next;
    showSeq++;
    api.setLauncherView(next);
  }

  /**
   * 窗口尺寸由这里统一管：搜索视图的高度随结果条数变（SearchView 自己调），
   * 剪贴板视图是固定的一屏。尺寸本身来自 Rust（见 lib/win.ts），
   * 剪贴板组件因此不用再去碰宿主窗口
   */
  $effect(() => {
    void showSeq;
    if (inClipboard) setSize(widthOf("clipboard"), maxHeight());
  });

  onMount(() => {
    // 每次呼出都重新问一次尺寸：这次可能是在另一块屏幕上弹出来的
    const show = listen<string>("launcher:show", async (e) => {
      await refreshMetrics();
      view = e.payload === "clipboard" || e.payload === "favorites" ? e.payload : "search";
      showSeq++;
    });
    // 隐藏够久了：回到搜索视图并清空现场，下次呼出是干净的
    const reset = listen("launcher:reset", () => {
      view = "search";
      resetSeq++;
    });
    refreshMetrics();
    return () => {
      show.then((f) => f());
      reset.then((f) => f());
    };
  });
</script>

<main>
  {#if inClipboard}
    <!-- 收藏和历史是同一个组件的两种模式：列表、右键菜单、多选粘贴都一样，
         区别只在看哪一批内容 -->
    <ClipboardView
      {showSeq}
      {resetSeq}
      mode={view === "favorites" ? "favorite" : "history"}
      onBack={() => switchTo("search")}
    />
  {:else}
    <SearchView {showSeq} {resetSeq} />
  {/if}
  <Toast />
</main>

<style>
  :global(html),
  :global(body) {
    background: transparent;
    overflow: hidden;
  }

  main {
    height: 100vh;
    display: flex;
    flex-direction: column;
    background: var(--floating);
    border-radius: var(--r-lg);
    overflow: hidden;
  }
</style>
