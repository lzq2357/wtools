<script lang="ts">
  /**
   * 轻提示的落点。每个窗口在根组件里放一个，内容来自 lib/feedback.svelte.ts。
   * 外观全部来自 components.css 的 `.toast`，这里只负责出现和消失。
   */
  import { dismiss, toast } from "./feedback.svelte";

  const current = $derived(toast());
</script>

{#if current}
  {#key current.seq}
    <!-- 点一下可以提前关掉：错误信息停留 4 秒，挡住了东西就自己收走。
         它只是个提示，没有键盘入口也不碍事——焦点还在用户正在用的控件上 -->
    <!-- svelte-ignore a11y_click_events_have_key_events -->
    <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
    <div class="toast" class:error={current.kind === "error"} role="status" onclick={dismiss}>
      {current.msg}
    </div>
  {/key}
{/if}

<style>
  .toast {
    /* 位置是布局，归页面；颜色、圆角、阴影来自 components.css */
    bottom: var(--sp-5);
    z-index: 50;
    pointer-events: auto;
    cursor: default;
    animation: rise var(--dur) var(--ease);
  }

  @keyframes rise {
    from {
      opacity: 0;
      transform: translate(-50%, 6px);
    }
    to {
      opacity: 1;
      transform: translate(-50%, 0);
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .toast {
      animation: none;
    }
  }
</style>
