<script lang="ts">
  /**
   * 居中弹窗：遮罩 + 面板 + 标题栏。
   *
   * 三个剪贴板弹窗以前各自抄了一份一模一样的 scrim 标记和居中定位
   * （`position:absolute; left:50%; top:50%; transform:translate(-50%,-50%)` 那套），
   * 差别只有宽度。收在这里之后，再加一个弹窗只用写内容。
   *
   * 点遮罩和按 Esc 都关——宿主不用再自己拦 Esc。
   */
  import type { Snippet } from "svelte";

  let {
    title,
    width = 480,
    hint,
    actions,
    children,
    onClose,
  }: {
    title: string;
    /** 面板宽度（像素），窗口窄时自动收到 90% */
    width?: number;
    /** 标题右边的灰色说明 */
    hint?: string;
    /** 标题栏右侧的按钮；不给就只有一个「关闭」 */
    actions?: Snippet;
    children: Snippet;
    onClose: () => void;
  } = $props();

  function onKeydown(e: KeyboardEvent) {
    if (e.key !== "Escape") return;
    // 捕获阶段拦下来：宿主窗口的通用关窗监听挂得更早，冒泡阶段轮不到这里
    e.preventDefault();
    e.stopPropagation();
    onClose();
  }
</script>

<svelte:window onkeydowncapture={onKeydown} />

<div class="scrim" role="presentation" onclick={onClose}></div>
<div class="sheet" role="dialog" aria-modal="true" style:width="min({width}px, 90%)">
  <div class="sheet-head">
    <strong>{title}</strong>
    {#if hint}<span class="hint">{hint}</span>{/if}
    <span class="spacer"></span>
    {#if actions}
      {@render actions()}
    {:else}
      <button class="btn sm" onclick={onClose}>关闭</button>
    {/if}
  </div>
  {@render children()}
</div>

<style>
  .scrim {
    z-index: 5;
  }

  .sheet {
    position: absolute;
    z-index: 6;
    left: 50%;
    top: 50%;
    transform: translate(-50%, -50%);
    max-height: 80%;
  }

  .sheet-head .hint {
    flex: none;
  }
</style>
