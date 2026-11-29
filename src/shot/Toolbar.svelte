<script lang="ts">
  /**
   * 截图标注的工具条：选工具、撤销重做、识别 / 保存 / 复制，以及选中工具后的颜色和粗细。
   *
   * 只管显示和点击，所有状态都在 App 那边——画布、选区、历史是一套互相咬合的东西，
   * 拆开反而更难读。样式沿用 shot.css 里的全局类。
   */
  import { icon } from "../lib/icons";
  import { COLORS, TOOLS, type Tool } from "./shapes";

  let {
    tool,
    /** 当前在调样式的工具：手上拿着的，或选中的那个图形 */
    styleTool,
    color,
    sizeIdx,
    canUndo,
    canRedo,
    x,
    y,
    width = $bindable(0),
    onTool,
    onStyle,
    onUndo,
    onRedo,
    onOcr,
    onPin,
    onSave,
    onCancel,
    onDone,
  }: {
    tool: Tool | null;
    styleTool: Tool | null;
    color: string;
    sizeIdx: number;
    canUndo: boolean;
    canRedo: boolean;
    x: number;
    y: number;
    width?: number;
    onTool: (t: Tool) => void;
    onStyle: (color: string | null, size: number | null) => void;
    onUndo: () => void;
    onRedo: () => void;
    onOcr: () => void;
    onPin: () => void;
    onSave: () => void;
    onCancel: () => void;
    onDone: () => void;
  } = $props();

  const SIZE_NAMES = ["小", "中", "大"];
</script>

<div class="toolbar" bind:clientWidth={width} style:left="{x}px" style:top="{y}px">
  <div class="row">
    {#each TOOLS as t (t.id)}
      <button class:on={tool === t.id} title="{t.name}（{t.key}）" onclick={() => onTool(t.id)}>
        {@html icon(t.id)}
      </button>
    {/each}
    <span class="sep"></span>
    <button title="撤销（⌘Z）" disabled={!canUndo} onclick={onUndo}>{@html icon("undo")}</button>
    <button title="重做（⇧⌘Z）" disabled={!canRedo} onclick={onRedo}>{@html icon("redo")}</button>
    <span class="sep"></span>
    <button title="识别文字（O）" onclick={onOcr}>{@html icon("ocr")}</button>
    <button title="钉在屏幕上（F）" onclick={onPin}>{@html icon("pin")}</button>
    <button title="保存（⌘S）" onclick={onSave}>{@html icon("save")}</button>
    <span class="sep"></span>
    <button title="退出（Esc）" onclick={onCancel}>{@html icon("close")}</button>
    <button class="done" title="复制到剪贴板（↩ / ⌘C / 双击）" onclick={onDone}>
      {@html icon("done")}
    </button>
  </div>
  {#if styleTool}
    <div class="row style">
      {#if styleTool !== "mosaic"}
        {#each COLORS as c (c)}
          <button
            class="color"
            class:on={color === c}
            style:--c={c}
            title={c}
            aria-label={c}
            onclick={() => onStyle(c, null)}
          ></button>
        {/each}
        <span class="sep"></span>
      {/if}
      {#each [0, 1, 2] as i (i)}
        <button
          class="dot"
          class:on={sizeIdx === i}
          title={SIZE_NAMES[i]}
          aria-label={SIZE_NAMES[i]}
          onclick={() => onStyle(null, i)}
        >
          <span style:width="{6 + i * 4}px" style:height="{6 + i * 4}px"></span>
        </button>
      {/each}
      <span class="hint">{styleTool === "mosaic" ? "块大小" : "⇧ 拖动可画正方形 / 水平线"}</span>
    </div>
  {/if}
</div>
