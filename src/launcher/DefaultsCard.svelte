<script lang="ts">
  import { onMount } from "svelte";
  import { api, type HotkeyRow, type Item } from "../lib/api";

  /**
   * 推荐功能的编辑器。自己不存配置——ID 从设置页传进来，改完回调出去，
   * 由设置页那一个 `save()` 统一提交，省得两处各写一遍保存和报错
   */
  let {
    ids,
    onChange,
  }: { ids: string[]; onChange: (ids: string[]) => Promise<void> | void } = $props();

  /** 带标题、图标的完整条目（后端按 ID 还原） */
  let items = $state<Item[]>([]);
  /** 所有可选命令（和快捷键页同一份清单） */
  let all = $state<HotkeyRow[]>([]);

  // 配置里的顺序是准的，展示用的标题图标从已取回的条目里找
  const picked = $derived(
    ids.map((id) => items.find((i) => i.id === id)).filter((i): i is Item => !!i),
  );

  const LAUNCHER_TOGGLE = "launcher.toggle";
  /** 还没被选中的命令，用来填「添加」下拉 */
  const candidates = $derived(all.filter((r) => r.id !== LAUNCHER_TOGGLE && !ids.includes(r.id)));

  async function load() {
    [items, all] = await Promise.all([api.launcherDefaults(), api.listHotkeys()]);
  }

  function move(index: number, delta: number) {
    const to = index + delta;
    if (to < 0 || to >= ids.length) return;
    const next = [...ids];
    [next[index], next[to]] = [next[to], next[index]];
    onChange(next);
  }

  function remove(id: string) {
    onChange(ids.filter((x) => x !== id));
  }

  async function add(e: Event) {
    const select = e.currentTarget as HTMLSelectElement;
    const id = select.value;
    select.value = "";
    if (!id) return;
    // 先等配置存下去：新加的那条要由后端按 ID 还原成带标题和图标的条目，
    // 不等它存完就去问，问到的还是上一版
    await onChange([...ids, id]);
    items = await api.launcherDefaults();
  }

  onMount(load);
</script>

<section>
  <h2>搜索框推荐</h2>
  <div class="card">
    <div class="row">
      <div class="label">
        <span>呼出搜索框、还没输入时显示哪些功能</span>
        <span class="hint">按这里的顺序排；剪贴板里有刚复制的内容时，针对它的建议排在更前面</span>
      </div>
      <select class="select" onchange={add}>
        <option value="">添加功能…</option>
        {#each candidates as c (c.id)}
          <option value={c.id}>{c.module} · {c.title}</option>
        {/each}
      </select>
    </div>

    {#if ids.length === 0}
      <p class="empty">没有推荐功能，呼出搜索框时只显示剪贴板建议</p>
    {:else}
      {#each picked as item, i (item.id)}
        <div class="row sub">
          <div class="label">
            <span>{item.icon} {item.title}</span>
            {#if item.subtitle}<span class="hint">{item.subtitle}</span>{/if}
          </div>
          <!-- 收进一个容器：.row 是 space-between，按钮各自为政的话每行会随标题长短错开 -->
          <div class="actions">
            <button class="btn sm arrow" disabled={i === 0} onclick={() => move(i, -1)} title="上移">
              ↑
            </button>
            <button
              class="btn sm arrow"
              disabled={i === ids.length - 1}
              onclick={() => move(i, 1)}
              title="下移"
            >
              ↓
            </button>
            <button class="btn sm danger" onclick={() => remove(item.id)}>移除</button>
          </div>
        </div>
      {/each}
    {/if}
  </div>
</section>

<style>
  .actions {
    flex: none;
    display: flex;
    align-items: center;
    gap: var(--sp-1);
  }

  /* 固定宽度，三行之间的按钮才会竖直对齐 */
  .arrow {
    width: 28px;
    padding: 0;
  }
</style>
