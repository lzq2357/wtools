<script lang="ts">
  /**
   * 剪贴板视图里的两个弹窗：字数统计、自定义操作的输出。
   * 都是「看一眼就关掉」的只读面板，放一起省得主视图再多两段模板。
   */
  import { api } from "../lib/api";
  import { fail, notify } from "../lib/feedback.svelte";
  import { STAT_LABELS, textStats } from "../lib/textStats";
  import Sheet from "../lib/Sheet.svelte";

  /** 要显示哪个弹窗（宿主拿它当状态） */
  export type SheetKind =
    | { type: "stats"; text: string }
    | { type: "output"; name: string; text: string };

  let { sheet, onClose }: { sheet: SheetKind; onClose: () => void } = $props();
</script>

{#if sheet.type === "stats"}
  {@const s = textStats(sheet.text)}
  <Sheet title="字数统计" width={480} {onClose}>
    <dl class="stats">
      {#each STAT_LABELS as [k, label] (k)}
        <div><dt>{label}</dt><dd>{s[k].toLocaleString()}</dd></div>
      {/each}
    </dl>
  </Sheet>
{:else}
  {@const out = sheet.text}
  <Sheet title={sheet.name} width={640} {onClose}>
    {#snippet actions()}
      <button class="btn sm" onclick={() => api.clipPasteText(out, false).then(() => notify("已复制"), fail)}>
        复制
      </button>
      <button class="btn sm" onclick={() => api.clipPasteText(out, true).catch(fail)}>粘贴</button>
      <button class="btn sm" onclick={onClose}>关闭</button>
    {/snippet}
    <pre class="output">{out || "（无输出）"}</pre>
  </Sheet>
{/if}

<style>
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
