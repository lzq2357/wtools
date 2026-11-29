<script lang="ts">
  /** 给一条记录加 / 删标签。加标签会连带收藏（后端的规矩，这里照实说明） */
  import { api, type ClipItem } from "../lib/api";
  import { fail } from "../lib/feedback.svelte";

  let {
    item,
    all,
    onChanged,
    onClose,
  }: {
    item: ClipItem;
    /** 已有的全部标签，填进补全候选 */
    all: string[];
    /** 标签改完了，让宿主刷新列表 */
    onChanged: () => Promise<void> | void;
    onClose: () => void;
  } = $props();

  let draft = $state("");

  async function set(tags: string[]) {
    try {
      await api.clipSetTags(item.id, tags);
      await onChanged();
    } catch (e) {
      fail(e);
    }
  }

  async function add() {
    const t = draft.trim();
    if (!t) return;
    draft = "";
    await set([...item.tags.filter((x) => x !== t), t]);
  }

  const remove = (t: string) => set(item.tags.filter((x) => x !== t));
</script>

<div class="scrim" role="presentation" onclick={onClose}></div>
<div class="sheet" role="dialog" aria-modal="true">
  <div class="sheet-head">
    <strong>编辑标签</strong>
    <button class="btn sm" onclick={onClose}>完成</button>
  </div>
  <p class="hint">添加标签会自动收藏这条记录</p>
  <div class="tag-list">
    {#each item.tags as t (t)}
      <span class="chip">#{t}<button onclick={() => remove(t)} title="移除">×</button></span>
    {:else}
      <span class="hint">还没有标签</span>
    {/each}
  </div>
  <!-- svelte-ignore a11y_autofocus -->
  <input
    class="input"
    bind:value={draft}
    placeholder="输入标签，回车添加"
    autofocus
    list="wtools-tags"
    onkeydown={(e) => {
      if (e.key === "Enter" && !e.isComposing) {
        e.preventDefault();
        add();
      }
    }}
  />
  <datalist id="wtools-tags">
    {#each all as t (t)}<option value={t}></option>{/each}
  </datalist>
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
    width: min(420px, 90%);
    max-height: 80%;
  }

  .tag-list {
    display: flex;
    flex-wrap: wrap;
    gap: var(--sp-1h);
  }

  .input {
    height: var(--h-lg);
  }
</style>
