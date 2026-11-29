<script lang="ts">
  /**
   * 批量导入：粘贴一份清单，一行一条，全部收进收藏。
   *
   * 行尾可以跟 `#标签`（一行几个都行），和下面那个统一标签合并——
   * 一份清单里各行标签不一样是常态，不然同一份清单得分几次导。
   * 看着像本机文件/目录的行按文件存，之后回车直接跳访达。
   *
   * 空行、`#` 开头的注释、自己重复的都跳过——手写的清单里这几样很常见。
   * 删除不走这里：那边是「批量删除」按钮，在列表上勾，不用再抄一遍内容。
   */
  import { api, type TagCount } from "../lib/api";
  import { fail, notify } from "../lib/feedback.svelte";
  import Sheet from "../lib/Sheet.svelte";

  let {
    tags,
    onClose,
    onDone,
  }: {
    /** 已有的标签（带条数），常用的几个直接点，其余靠输入框补全 */
    tags: TagCount[];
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
      const r = await api.bulkFavorite(text, tag);
      const parts = [
        r.added ? `新增 ${r.added}` : "",
        r.updated ? `补上收藏/标签 ${r.updated}` : "",
        r.skipped ? `已有 ${r.skipped}` : "",
        r.ignored ? `跳过 ${r.ignored}` : "",
      ];
      notify(parts.filter(Boolean).join(" · ") || "没有可处理的内容");
      await onDone();
      onClose();
    } catch (e) {
      fail(e);
    } finally {
      busy = false;
    }
  }

  $effect(() => void box?.focus());

  /** 标签多了之后别铺一墙：只摆常用的前几个，剩下的在输入框里打字补全 */
  const TOP = 8;
  const top = $derived(
    [...tags].sort((a, b) => b.count - a.count || a.name.localeCompare(b.name)).slice(0, TOP),
  );
</script>

<Sheet title="批量导入" hint="一行一条；行尾可跟 #标签；空行和 # 开头的注释跳过" width={680} {onClose}>
  {#snippet actions()}
    <span></span>
  {/snippet}
  <!-- svelte-ignore a11y_autofocus -->
  <textarea
    class="input body"
    bind:this={box}
    bind:value={text}
    spellcheck="false"
    autofocus
    placeholder={"粘贴一份清单，一行一条，例如：\nint-website-fin-payment-engine #支付 #核心\next-website-fin-cashier-core #收银台\n~/workspace/wtools #目录"}
  ></textarea>
  <label class="tag">
    <span>标签</span>
    <input class="input" bind:value={tag} placeholder="可留空；每行还能在行尾单独写 #标签" list="wtools-bulk-tags" />
    <datalist id="wtools-bulk-tags">
      {#each tags as t (t.name)}<option value={t.name}></option>{/each}
    </datalist>
  </label>
  {#if top.length}
    <div class="picks">
      {#each top as t (t.name)}
        <button
          class="pill"
          class:on={tag.trim() === t.name}
          onclick={() => (tag = tag.trim() === t.name ? "" : t.name)}
        >
          #{t.name}
        </button>
      {/each}
      {#if tags.length > TOP}
        <span class="hint">共 {tags.length} 个，其余在上面打字补全</span>
      {/if}
    </div>
  {/if}
  <div class="foot">
    <span class="hint">{count ? `将处理 ${count} 条` : "还没有内容"}</span>
    <span class="spacer"></span>
    <button class="btn sm" onclick={onClose}>取消</button>
    <button class="btn sm primary" disabled={!count || busy} onclick={run}>
      {busy ? "导入中…" : `导入这 ${count} 条`}
    </button>
  </div>
</Sheet>

<style>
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

  /* 已有的标签直接点，省得照着拼写 */
  .picks {
    display: flex;
    flex-wrap: wrap;
    gap: var(--sp-1h);
  }

  .foot {
    display: flex;
    align-items: center;
    gap: var(--sp-1h);
  }
</style>
