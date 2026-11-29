<script lang="ts">
  /**
   * 「这一类里哪些可以出现在搜索框」的勾选清单。
   *
   * 整类开关是全有或全无，但真正碍事的常常只是其中几个：
   * 装了一堆没在用的应用、某个入口和常用应用重名。这里逐条勾。
   *
   * 存的是**排除**名单而不是包含名单：新装的应用、以后新加的功能命令
   * 默认都该能搜到，存包含名单就得每加一个都回来勾一次。
   */
  import type { Snippet } from "svelte";
  import { fuzzy } from "../lib/fuzzy.svelte";
  import type { SearchEntry } from "../lib/api";

  let {
    title = "",
    entries,
    hidden,
    disabled = false,
    action,
    onChange,
  }: {
    /** 标题里计数前面那几个字；留空就只有计数 */
    title?: string;
    entries: SearchEntry[];
    /** 当前被排除的 id */
    hidden: string[];
    /** 整类都关着的时候，逐条勾没有意义 */
    disabled?: boolean;
    /** 每行右端的额外动作（功能页的「设为推荐」） */
    action?: Snippet<[SearchEntry]>;
    onChange: (hidden: string[]) => void;
  } = $props();

  let filter = $state("");

  // 支持拼音：应用名和功能名多是中文
  const found = fuzzy(
    () => entries,
    () => filter,
    (e) => e.title,
  );
  const shown = $derived(found.list);
  const off = $derived(new Set(hidden));
  const on = $derived(entries.length - off.size);

  function toggle(id: string) {
    const next = new Set(off);
    if (next.has(id)) next.delete(id);
    else next.add(id);
    onChange([...next]);
  }

  /** 全开 / 全关，针对的是当前筛出来的这些——筛完再全选才有意义 */
  function setAll(want: boolean) {
    const next = new Set(off);
    for (const e of shown) {
      if (want) next.delete(e.id);
      else next.add(e.id);
    }
    onChange([...next]);
  }

  const allOn = $derived(shown.length > 0 && shown.every((e) => !off.has(e.id)));
</script>

<section class:dim={disabled}>
  <div class="feature-head">
    <h2>
      {title ? `${title} · ` : ""}{on} / {entries.length} 可搜{filter.trim()
        ? ` · 筛出 ${shown.length} 个`
        : ""}
    </h2>
    <div class="tools">
      {#if entries.length > 8}
        <input class="input sm find" bind:value={filter} placeholder="筛选…" spellcheck="false" />
      {/if}
      <button class="btn sm" onclick={() => setAll(!allOn)} disabled={disabled || !shown.length}>
        {allOn ? "全不选" : "全选"}
      </button>
    </div>
  </div>

  <div class="card list">
    {#each shown as e (e.id)}
      <div class="row pick">
        <!-- 勾选框和文字包在一个 label 里：整条都能点。
             右边的动作按钮要留在 label 外面，不然点它会顺手把勾也翻了 -->
        <label class="hit">
          <input type="checkbox" checked={!off.has(e.id)} {disabled} onchange={() => toggle(e.id)} />
          <div class="label">
            <span>{e.icon ? `${e.icon} ` : ""}{e.title}</span>
            <span class="hint" class:path={!e.icon}>{e.subtitle}</span>
          </div>
        </label>
        {@render action?.(e)}
      </div>
    {:else}
      <div class="row">
        <div class="label">
          <span>{entries.length ? "没有匹配的" : "还没读到内容"}</span>
          {#if !entries.length}
            <span class="hint">应用索引是开机后在后台建的，稍等一下再回来看</span>
          {/if}
        </div>
      </div>
    {/each}
  </div>
</section>

<style>
  /* 整类关掉时清单还留着（能看见自己勾过什么），但别抢视线 */
  .dim {
    opacity: 0.5;
  }

  .tools {
    display: flex;
    align-items: center;
    gap: var(--sp-2);
  }

  .find {
    width: 10em;
  }

  /* 几百个应用也不会把设置页拉成长卷轴 */
  .list {
    max-height: 420px;
    overflow-y: auto;
  }

  /* 勾在左、名字跟着勾走；右端留给可选的动作按钮 */
  .hit {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: var(--sp-3);
    cursor: default;
  }

  .hit input {
    flex: none;
    accent-color: var(--accent);
  }

  .hit:has(input:disabled) {
    cursor: default;
  }
</style>
