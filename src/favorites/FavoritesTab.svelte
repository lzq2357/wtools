<script lang="ts">
  import { onMount } from "svelte";
  import { api, type FavoritesSettings, type TagCount } from "../lib/api";
  import { fail, notify } from "../lib/feedback.svelte";
  import { fuzzy } from "../lib/fuzzy.svelte";
  import ConfirmButton from "../lib/ConfirmButton.svelte";
  import SearchSourceRow from "../settings/SearchSourceRow.svelte";
  import ScopeRows from "../clipboard/ScopeRows.svelte";

  const LINE_OPTIONS = [2, 3, 4, 5, 6, 8, 10, 15, 20];

  let cfg = $state<FavoritesSettings | null>(null);
  let tags = $state<TagCount[]>([]);
  /** 正在改名的标签；draft 是新名字 */
  let editing = $state<{ name: string; draft: string } | null>(null);
  let nameBox = $state<HTMLInputElement>();
  /** 标签多了之后，先筛一下再找 */
  let filter = $state("");

  /** 点「改名」就能直接打字：聚焦并全选，否则还要再点一下输入框 */
  function startRename(name: string) {
    editing = { name, draft: name };
    queueMicrotask(() => {
      nameBox?.focus();
      nameBox?.select();
    });
  }

  /** 常用的排前面；带 N 条的标签比名字靠前更有用 */
  const sorted = $derived([...tags].sort((a, b) => b.count - a.count || a.name.localeCompare(b.name)));
  // 筛选支持拼音：标签多是中文
  const found = fuzzy(
    () => sorted,
    () => filter,
    (t) => t.name,
  );
  const shown = $derived(found.list);

  async function load() {
    try {
      [cfg, tags] = await Promise.all([api.getFavoritesSettings(), api.clipTagCounts()]);
    } catch (e) {
      fail(e);
    }
  }

  async function rename() {
    if (!editing) return;
    const { name, draft } = editing;
    const next = draft.trim();
    if (!next || next === name) {
      editing = null;
      return;
    }
    try {
      const n = await api.clipRenameTag(name, next);
      const merged = tags.some((t) => t.name === next);
      notify(merged ? `已并入「${next}」，改了 ${n} 条` : `已改名为「${next}」，改了 ${n} 条`);
      editing = null;
      await load();
    } catch (e) {
      fail(e);
    }
  }

  async function removeTag(name: string) {
    try {
      const n = await api.clipRenameTag(name, null);
      notify(`已删掉标签「${name}」，${n} 条收藏不再带它`);
      await load();
    } catch (e) {
      fail(e);
    }
  }

  async function save() {
    if (!cfg) return;
    try {
      await api.setFavoritesSettings(cfg);
      await load();
    } catch (e) {
      fail(e);
    }
  }

  onMount(load);
</script>

<header>
  <h1>收藏</h1>
  <p>剪贴板里标了星的内容，单独一页；在剪贴板里选中按 ⌘S 即可收藏</p>
</header>

<SearchSourceRow
  source="favorites"
  label="收藏的内容出现在搜索框里"
  hint="直接搜收藏，回车粘贴；收藏的文件 / 目录回车跳访达"
  note="开关管搜不搜，下面两条管在多大范围里搜。收藏默认不限：攒着就是为了几个月后
        还能翻出来，条数也远少于历史，真积到几千条再收紧也不迟"
>
  {#snippet extra()}
    {#if cfg}
      <ScopeRows
        scope={cfg.search_scope}
        what="收藏"
        onChange={(search_scope) => {
          cfg!.search_scope = search_scope;
          save();
        }}
      />
    {/if}
  {/snippet}
</SearchSourceRow>

{#if cfg}
  <section>
    <h2>显示</h2>
    <div class="card">
      <div class="row">
        <div class="label">
          <span>已收藏 {cfg.count} 条{cfg.tags ? ` · ${cfg.tags} 个标签` : ""}</span>
          <span class="hint">
            收藏页里可按标签筛选（tab 轮换），右上角有「批量收藏 / 批量删除」，一行一条
          </span>
        </div>
      </div>
      <div class="row">
        <div class="label">
          <span>每条最多显示行数</span>
          <span class="hint">
            和剪贴板历史分开配：收藏多是长 SQL、清单这类，历史多是随手复制的碎片
          </span>
        </div>
        <select class="select" bind:value={cfg.max_lines} onchange={save}>
          {#each LINE_OPTIONS as n (n)}<option value={n}>{n} 行</option>{/each}
        </select>
      </div>
    </div>
  </section>

  <section>
    <div class="feature-head">
      <h2>标签{tags.length ? ` · ${tags.length} 个` : ""}</h2>
      {#if tags.length > 8}
        <input class="input sm find" bind:value={filter} placeholder="筛选标签…" spellcheck="false" />
      {/if}
    </div>
    <div class="card tags">
      {#each shown as t (t.name)}
        <div class="row">
          {#if editing?.name === t.name}
            <input
              class="input sm name"
              bind:this={nameBox}
              bind:value={editing.draft}
              onkeydown={(e) => {
                if (e.key === "Enter" && !e.isComposing) rename();
                else if (e.key === "Escape") editing = null;
              }}
            />
            <div class="btns">
              <button class="btn" onclick={() => (editing = null)}>取消</button>
              <button class="btn primary" onclick={rename}>改名</button>
            </div>
          {:else}
            <div class="label">
              <span>#{t.name}</span>
              <span class="hint">{t.count} 条收藏</span>
            </div>
            <div class="btns">
              <button class="btn" onclick={() => startRename(t.name)}>改名</button>
              <ConfirmButton onConfirm={() => removeTag(t.name)} />
            </div>
          {/if}
        </div>
      {:else}
        <div class="row">
          <div class="label">
            <span>{filter.trim() ? "没有匹配的标签" : "还没有标签"}</span>
            <span class="hint">在收藏页右键某条记录选「编辑标签」，或批量导入时填一个</span>
          </div>
        </div>
      {/each}
    </div>
    <p class="note">
      改名会改掉所有带这个标签的收藏；改成已有的名字就并成一个。
      删除只是把标签摘掉，收藏本身还在
    </p>
  </section>

  <section>
    <h2>与剪贴板历史的关系</h2>
    <div class="card">
      <div class="row">
        <div class="label">
          <span>收藏过的不再出现在剪贴板历史里</span>
          <span class="hint">
            两边各管各的：历史只剩没收藏的内容。收藏本身不受影响，也仍然不会被清理规则删掉
          </span>
        </div>
        <input type="checkbox" class="switch" bind:checked={cfg.hide_in_history} onchange={save} />
      </div>
    </div>
    <p class="note">收藏和历史是同一份数据，清空历史、切换数据目录这些在「剪贴板」里设置</p>
  </section>
{/if}

<style>
  .name {
    flex: 1;
    margin-right: var(--sp-3);
  }

  .find {
    width: 10em;
  }

  /* 标签攒到几十个也不会把设置页拉成长卷轴 */
  .tags {
    max-height: 340px;
    overflow-y: auto;
  }
</style>
