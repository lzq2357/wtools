<script lang="ts">
  /**
   * 贴图：钉在屏幕上的一张截图。
   *
   * 能做的事故意很少——拖着挪位置、双击或 Esc 关掉、⌘C 复制。
   * 它是放在旁边对照着看的东西，不是又一个编辑器；要改就重新截。
   */
  import { onMount } from "svelte";
  import { invoke } from "@tauri-apps/api/core";
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import Toast from "../lib/Toast.svelte";
  import { fail, notify } from "../lib/feedback.svelte";

  /**
   * 画在 canvas 上，而不是给 <img> 一个 blob: 地址。
   * 第一版用的是 blob 地址，被页面的 CSP 拦了（img-src 里没有 blob:）——
   * 窗口钉出来了、描边也有，中间却是透的，透过去看到的是底下的桌面。
   * 从字节直接解码再画，不经过任何地址，也就不用为这一处放宽 CSP
   */
  let canvas = $state<HTMLCanvasElement>();
  const win = getCurrentWindow();

  const close = () => win.close();

  async function copy() {
    try {
      await invoke("pin_copy");
      notify("已复制");
    } catch (e) {
      fail(e);
    }
  }

  function onKey(e: KeyboardEvent) {
    if (e.key === "Escape" || (e.metaKey && e.key.toLowerCase() === "w")) {
      e.preventDefault();
      close();
    } else if (e.metaKey && e.key.toLowerCase() === "c") {
      e.preventDefault();
      copy();
    }
  }

  /** 按住哪儿都能拖：整张图就是把手。双击的第二下不算拖（否则关不掉） */
  function onDown(e: MouseEvent) {
    if (e.button === 0 && e.detail === 1) win.startDragging();
  }

  onMount(() => {
    invoke<ArrayBuffer>("pin_image")
      .then((buf) => createImageBitmap(new Blob([buf], { type: "image/png" })))
      .then((bmp) => {
        if (!canvas) return;
        canvas.width = bmp.width;
        canvas.height = bmp.height;
        canvas.getContext("2d")!.drawImage(bmp, 0, 0);
        bmp.close();
      })
      .catch((e) => {
        // 图出不来就别留一个空框在屏幕上
        fail(e);
        close();
      });
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("keydown", onKey);
    };
  });
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  class="pin"
  title="拖动挪位置 · 双击或 Esc 关闭 · ⌘C 复制"
  onmousedown={onDown}
  ondblclick={close}
  oncontextmenu={(e) => e.preventDefault()}
>
  <canvas bind:this={canvas}></canvas>
  <!-- 鼠标移上来才出现：贴图平时要干净，但「怎么关」不能只靠记住双击 -->
  <button class="x" title="关闭（双击 / Esc）" aria-label="关闭" onmousedown={(e) => e.stopPropagation()} onclick={close}>
    ×
  </button>
</div>
<Toast />

<style>
  :global(html),
  :global(body) {
    background: transparent;
    overflow: hidden;
  }

  /* 四周 6px 留给阴影和描边，和 Rust 那边的 MARGIN 对应——图本身正好盖在截取的位置上 */
  .pin {
    position: fixed;
    inset: 6px;
    cursor: move;
    border-radius: 2px;
    /* 描边让它和底下一模一样的内容分得开，否则钉上去看不出钉了没有 */
    box-shadow:
      0 0 0 1px var(--accent),
      0 2px 6px rgba(0, 0, 0, 0.35);
    user-select: none;
    -webkit-user-select: none;
  }

  .x {
    position: absolute;
    top: 4px;
    right: 4px;
    width: 20px;
    height: 20px;
    padding: 0;
    border: 0;
    border-radius: 50%;
    background: rgba(0, 0, 0, 0.55);
    color: #fff;
    font-size: 14px;
    line-height: 20px;
    cursor: default;
    opacity: 0;
    transition: opacity 0.12s;
  }

  .pin:hover .x {
    opacity: 1;
  }

  /* 画布按图的像素尺寸开，显示时缩回逻辑尺寸——Retina 上才不糊 */
  canvas {
    display: block;
    width: 100%;
    height: 100%;
    border-radius: 2px;
    /* 图画上去之前先垫一层底色：就算哪天又出不来，看到的也是一块灰而不是透明 */
    background: var(--surface-2);
  }
</style>
