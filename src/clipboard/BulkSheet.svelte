<script lang="ts">
  /**
   * 批量收藏 / 批量删除：一行一条。
   *
   * 两边用同一套行规则（空行、`#` 开头的注释、自己重复的都跳过），
   * 所以同一份清单既能拿来加、也能拿来删——这正是「清单维护」的用法：
   * 手上有一份服务 appId / 常用 SQL，想加就加、想撤就撤。
   */
  import { api } from "../lib/api";
  import { fail, notify } from "../lib/feedback.svelte";

  export type BulkMode = "favorite" | "delete";

  let {
    mode,
    onClose,
    onDone,
  }: {
    mode: BulkMode;
    onClose: () => void;
    /** 真改动了，让宿主刷新列表 */
    onDone: () => Promise<void> | void;
  } = $props();

  let text = $state("");
  let tag = $state("");
  let busy = $state(false);
  let box = $state<HTMLTextAreaElement>();

  /** 真正会被处理的条数——**要去重**，否则按钮上写的数和实际的对不上 */
  const count = $derived(
    new Set(
      text
        .split("\n")
        .map((l) => l.trim())
        .filter((l) => l && !l.startsWith("#")),
    ).size,
  );

  async function run() {
    if (!count || busy) return;
    busy = true;
    try {
      const parts =
        mode === "favorite"
          ? await api.bulkFavorite(text, tag).then((r) => [
              r.added ? `新增 ${r.added}` : "",
              r.updated ? `补上收藏/标签 ${r.updated}` : "",
              r.skipped ? `已有 ${r.skipped}` : "",
              r.ignored ? `跳过 ${r.ignored}` : "",
            ])
          : await api.bulkDelete(text).then((r) => [
              r.deleted ? `已删除 ${r.deleted}` : "",
              r.missing ? `没找到 ${r.missing}` : "",
              r.ignored ? `跳过 ${r.ignored}` : "",
            ]);
      notify(parts.filter(Boolean).join(" · ") || "没有可处理的内容");
      await onDone();
      onClose();
    } catch (e) {
      fail(e);
    } finally {
      busy = false;
    }
  }

  $effect(() => {
    void mode;
    box?.focus();
  });
</script>

<div class="scrim" role="presentation" onclick={onClose}></div>
<div class="sheet" role="dialog" aria-modal="true">
  <div class="sheet-head">
    <strong>{mode === "favorite" ? "批量收藏" : "批量删除"}</strong>
    <span class="hint">一行一条；空行和 # 开头的注释跳过，重复的只算一次</span>
  </div>
  <!-- svelte-ignore a11y_autofocus -->
  <textarea
    class="input body"
    bind:this={box}
    bind:value={text}
    spellcheck="false"
    autofocus
    placeholder={mode === "favorite"
      ? "粘贴一份清单，一行一条，例如：\nint-website-fin-payment-engine\next-website-fin-cashier-core"
      : "一行一条，按内容完全相同去找"}
  ></textarea>
  {#if mode === "favorite"}
    <label class="tag">
      <span>标签</span>
      <input class="input" bind:value={tag} placeholder="可留空；这一页能按标签筛选" />
    </label>
  {:else}
    <p class="err">按内容完全相同去找，找到就从剪贴板库里删掉，不可恢复</p>
  {/if}
  <div class="foot">
    <span class="hint">{count ? `将处理 ${count} 条` : "还没有内容"}</span>
    <span class="spacer"></span>
    <button class="btn sm" onclick={onClose}>取消</button>
    <button
      class="btn sm"
      class:primary={mode === "favorite"}
      class:danger={mode === "delete"}
      disabled={!count || busy}
      onclick={run}
    >
      {busy ? "处理中…" : mode === "favorite" ? `收藏这 ${count} 条` : `删除这 ${count} 条`}
    </button>
  </div>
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
    width: min(680px, 90%);
    max-height: 80%;
  }

  .body {
    flex: 1;
    min-height: 220px;
    resize: none;
  }

  .tag {
    display: flex;
    align-items: center;
    gap: var(--sp-2);
  }

  .tag .input {
    flex: 1;
  }

  .foot {
    display: flex;
    align-items: center;
    gap: var(--sp-1h);
  }
</style>
