<script lang="ts">
  /**
   * 搜索框面板。只有搜索这一件事：收藏和剪贴板历史以前是这里的两个视图，
   * 现在各有各的面板（见 clips/App.svelte），开着它们也不耽误呼出搜索框。
   */
  import { listen } from "@tauri-apps/api/event";
  import { onMount } from "svelte";
  import Toast from "../lib/Toast.svelte";
  import SearchView from "./SearchView.svelte";
  import { refreshMetrics } from "./win";

  // 每次呼出递增，视图据此重新聚焦输入框
  let showSeq = $state(0);
  // 「保留现场」到期时递增，视图据此清空查询和选择。
  // 到期的判定在 Rust（见 window.rs 的 schedule_reset）：窗口隐藏时
  // WKWebView 会压制前端计时器，放这边会拖到下次显示才清，正好闪一下旧内容
  let resetSeq = $state(0);

  onMount(() => {
    // 每次呼出都重新问一次尺寸：这次可能是在另一块屏幕上弹出来的
    const show = listen("launcher:show", async () => {
      await refreshMetrics();
      showSeq++;
    });
    // 隐藏够久了：清空现场，下次呼出是干净的
    const reset = listen("launcher:reset", () => resetSeq++);
    refreshMetrics();
    return () => {
      show.then((f) => f());
      reset.then((f) => f());
    };
  });
</script>

<main>
  <SearchView {showSeq} {resetSeq} />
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
