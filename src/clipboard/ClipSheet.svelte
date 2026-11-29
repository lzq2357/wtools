<script lang="ts">
  /**
   * 剪贴板视图里的两个弹窗：字数统计、自定义操作的输出。
   * 都是「看一眼就关掉」的只读面板，放一起省得主视图再多两段模板。
   */
  import { api } from "../lib/api";
  import { fail, notify } from "../lib/feedback.svelte";
  import { STAT_LABELS, textStats } from "../lib/textStats";

  export type Sheet =
    | { type: "stats"; text: string }
    | { type: "output"; name: string; text: string };

  let { sheet, onClose }: { sheet: Sheet; onClose: () => void } = $props();
</script>

<div class="scrim" role="presentation" onclick={onClose}></div>
<div class="sheet" role="dialog" aria-modal="true">
  {#if sheet.type === "stats"}
    {@const s = textStats(sheet.text)}
    <div class="sheet-head">
      <strong>字数统计</strong>
      <button class="btn sm" onclick={onClose}>关闭</button>
    </div>
    <dl class="stats">
      {#each STAT_LABELS as [k, label] (k)}
        <div><dt>{label}</dt><dd>{s[k].toLocaleString()}</dd></div>
      {/each}
    </dl>
  {:else}
    {@const out = sheet.text}
    <div class="sheet-head">
      <strong>{sheet.name}</strong>
      <button class="btn sm" onclick={() => api.clipPasteText(out, false).then(() => notify("已复制"), fail)}>
        复制
      </button>
      <button class="btn sm" onclick={() => api.clipPasteText(out, true).catch(fail)}>粘贴</button>
      <button class="btn sm" onclick={onClose}>关闭</button>
    </div>
    <pre class="output">{out || "（无输出）"}</pre>
  {/if}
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
    width: min(640px, 90%);
    max-height: 80%;
  }

  .output {
    flex: 1;
    min-height: 0;
    overflow: auto;
    padding: var(--sp-3);
    border-radius: var(--r-md);
    background: var(--surface-2);
    font-family: var(--font-mono);
    font-size: var(--fs-sm);
    line-height: 1.55;
    white-space: pre-wrap;
    word-break: break-word;
    user-select: text;
    -webkit-user-select: text;
  }

  .stats {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: var(--sp-2);
  }

  .stats div {
    padding: var(--sp-3);
    border-radius: var(--r-md);
    background: var(--surface-2);
  }

  .stats dt {
    font-size: var(--fs-xs);
    color: var(--text-secondary);
  }

  .stats dd {
    font-size: var(--fs-xl);
    font-weight: var(--fw-semibold);
    margin-top: 2px;
    font-variant-numeric: tabular-nums;
  }
</style>
