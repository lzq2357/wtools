<script lang="ts">
  /**
   * 功能页。一个功能在这一页上只出现一次。
   *
   * 以前是两份清单：通用页的「搜索框推荐」管「呼出就显示哪几个」，这一页管
   * 「打字能不能搜到」。同一批东西列两遍，还得在两个页面之间对着看。
   *
   * 现在合成一份：推荐的那几个提到上面单独一块（它们是有序的），
   * 其余的留在下面勾「能不能搜到」，想推荐就从下面提上去。
   */
  import { onMount } from "svelte";
  import { api, type SearchEntry } from "../lib/api";
  import { fail } from "../lib/feedback.svelte";
  import SearchSourceRow from "./SearchSourceRow.svelte";
  import SourceList from "./SourceList.svelte";
  import WebSearchSection from "./WebSearchSection.svelte";

  let commands = $state<SearchEntry[]>([]);

  onMount(async () => {
    try {
      commands = await api.searchCommands();
    } catch (e) {
      fail(e);
    }
  });
</script>

<header>
  <h1>功能</h1>
  <p>wtools 自己的入口：JSON 格式化、截图、二维码这些，在搜索框里打名字就能进</p>
</header>

<SearchSourceRow
  source="commands"
  label="功能命令出现在搜索框里"
  hint="关掉就只能靠快捷键和下面的推荐进功能了"
  note="挡掉的只是搜索框这条路——它的全局快捷键照常生效，推荐也照样显示"
>
  {#snippet children(general, patch)}
    <!-- 和 launcher_defaults 一一对应：认不出来的也留一行（访达那两条只在访达里
         才有意义的命令就不在这份清单里），不然配过的东西会无声消失、还取消不掉 -->
    {@const pinned = general.launcher_defaults.map((id) => ({
      id,
      entry: commands.find((c) => c.id === id),
    }))}
    {@const rest = commands.filter((c) => !general.launcher_defaults.includes(c.id))}

    {#snippet promote(e: SearchEntry)}
      <!-- 推荐必然要能被执行，所以提上去的同时把它从「挡掉」名单里摘掉 -->
      <button
        class="btn sm"
        onclick={() =>
          patch({
            launcher_defaults: [...general.launcher_defaults, e.id],
            sources: {
              ...general.sources,
              hidden_commands: general.sources.hidden_commands.filter((id) => id !== e.id),
            },
          })}
      >
        设为推荐
      </button>
    {/snippet}

    <section>
      <h2>呼出时直接显示 · {pinned.length} 个</h2>
      <div class="card">
        {#each pinned as { id, entry }, i (id)}
          <div class="row">
            <div class="label">
              <span>{entry ? `${entry.icon ?? ""} ${entry.title}`.trim() : id}</span>
              <span class="hint" class:err={!entry}>
                {entry?.subtitle ?? "这条功能已经不在了，取消掉吧"}
              </span>
            </div>
            <!-- 收进一个容器：.row 是两端对齐，按钮各自为政的话每行会随标题长短错开 -->
            <div class="btns">
              <button
                class="btn sm arrow"
                disabled={i === 0}
                title="上移"
                onclick={() => patch({ launcher_defaults: swap(general.launcher_defaults, i, -1) })}
              >
                ↑
              </button>
              <button
                class="btn sm arrow"
                disabled={i === pinned.length - 1}
                title="下移"
                onclick={() => patch({ launcher_defaults: swap(general.launcher_defaults, i, 1) })}
              >
                ↓
              </button>
              <button
                class="btn sm plain remove"
                onclick={() =>
                  patch({
                    launcher_defaults: general.launcher_defaults.filter((x) => x !== id),
                  })}
              >
                取消推荐
              </button>
            </div>
          </div>
        {:else}
          <div class="row">
            <div class="label">
              <span>一个都没推荐</span>
              <span class="hint">
                呼出搜索框时就只有针对剪贴板内容的建议；在下面挑几个常用的「设为推荐」
              </span>
            </div>
          </div>
        {/each}
      </div>
      <p class="note">
        按这里的顺序排；剪贴板里有刚复制的内容时，针对它的建议排在这些前面。
        取消推荐不影响搜索——打字照样搜得到
      </p>
    </section>

    <SourceList
      title="其余功能"
      entries={rest}
      hidden={general.sources.hidden_commands}
      disabled={!general.sources.commands}
      action={promote}
      onChange={(hidden) =>
        patch({ sources: { ...general.sources, hidden_commands: hidden } })}
    />
  {/snippet}
</SearchSourceRow>

<WebSearchSection />

<script module lang="ts">
  /** 和相邻的那条换位置；越界就原样返回 */
  function swap(ids: string[], index: number, delta: number): string[] {
    const to = index + delta;
    if (to < 0 || to >= ids.length) return ids;
    const next = [...ids];
    [next[index], next[to]] = [next[to], next[index]];
    return next;
  }
</script>

<style>
  /* 固定宽度，几行之间的箭头才竖直对齐 */
  .arrow {
    width: 28px;
    padding: 0;
  }
</style>
