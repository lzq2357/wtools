<script lang="ts">
  /**
   * 收藏 / 剪贴板历史各自的面板（Rust 那头见 clip_panel.rs）。
   *
   * 它们以前是搜索框里的两个视图：同一块面板，呼出搜索框就把收藏顶掉了。
   * 现在一人一块，和搜索框互不相干。列表还是那个 ClipboardView，这里只是它的壳。
   *
   * 同一个页面两块面板共用，看窗口标签分辨：`favorites` 看收藏，`clipboard` 看历史。
   */
  import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
  import { onMount } from "svelte";
  import Toast from "../lib/Toast.svelte";
  import ClipboardView from "../clipboard/ClipboardView.svelte";

  /** 开发模拟层里没有窗口标签，用网址参数顶替：clips.html?mode=clipboard */
  function ownLabel(): string {
    try {
      return getCurrentWebviewWindow().label;
    } catch {
      return new URLSearchParams(location.search).get("mode") ?? "favorites";
    }
  }
  const favorites = ownLabel() !== "clipboard";

  // 每次被呼出加一：列表据此刷新（隐藏期间多半又复制了东西）、把焦点放回搜索框
  let showSeq = $state(0);

  onMount(() => {
    let un: Promise<() => void> = Promise.resolve(() => {});
    try {
      un = getCurrentWebviewWindow().listen("panel:show", () => showSeq++);
    } catch {
      // 浏览器里没有窗口这回事
    }
    return () => void un.then((f) => f());
  });
</script>

<main>
  <ClipboardView {showSeq} mode={favorites ? "favorite" : "history"} />
  <Toast />
</main>

<style>
  :global(html),
  :global(body) {
    background: transparent;
    overflow: hidden;
  }

  /* 和搜索框同一副外观：毛玻璃底上铺一层浮层色，圆角与窗口的圆角一致 */
  main {
    height: 100vh;
    display: flex;
    flex-direction: column;
    background: var(--floating);
    border-radius: var(--r-lg);
    overflow: hidden;
  }
</style>
