<script lang="ts">
  /**
   * 「出现在搜索框里」那一行开关，放在各功能自己的配置页上。
   *
   * 开关值存在通用设置的 `sources` 里（搜索那条路上要一次读完，分散存反而难办），
   * 但**改**它的地方该跟着功能走：想管书签往外吐不吐，就该在书签页上看见这个开关，
   * 而不是回通用页去找一个列了五类东西的清单。
   *
   * 自己读自己写：通用设置的补丁是部分更新，几个页面各改各的字段不会互相覆盖。
   * 需要在开关底下再跟一份逐条勾选的清单时，用 `children`（见应用页、功能页）。
   */
  import type { Snippet } from "svelte";
  import { onMount } from "svelte";
  import { api, type GeneralPatch, type GeneralSettings, type SearchSources } from "../lib/api";
  import { fail } from "../lib/feedback.svelte";

  /** 只有布尔的那几个键是开关，hidden_* 是排除名单 */
  type Toggle = {
    [K in keyof SearchSources]: SearchSources[K] extends boolean ? K : never;
  }[keyof SearchSources];

  let {
    source,
    label,
    hint,
    note = "关掉就彻底不参与搜索：匹配都不跑，按键时也没有它的开销",
    extra,
    children,
  }: {
    source: Toggle;
    label: string;
    hint: string;
    /** 开关底下那句灰字 */
    note?: string;
    /**
     * 同一张卡片里、开关下面的额外几行。
     *
     * 和 `children` 的区别：这里放的是「还在说搜索框这件事」的设置
     * （搜索范围就是——开关管搜不搜，范围管在多大范围里搜），
     * 挤在一张卡片里才读得出是一回事；`children` 放的是底下另起一块的清单
     */
    extra?: Snippet;
    /**
     * 开关之后的内容，拿到整份通用设置和写回的方法。
     *
     * 给的是整份而不只是 `sources`：功能页那边还要动 `launcher_defaults`
     * （呼出时显示哪几个），两样东西在一个页面上，就该走同一个读写口子
     */
    children?: Snippet<[GeneralSettings, (p: GeneralPatch) => Promise<void>]>;
  } = $props();

  let general = $state<GeneralSettings | null>(null);

  async function patch(p: GeneralPatch) {
    if (general) general = { ...general, ...p }; // 先动界面，开关才跟手
    try {
      general = await api.generalSet(p);
    } catch (e) {
      fail(e);
      general = await api.generalGet();
    }
  }

  const sources = $derived(general?.sources ?? null);

  onMount(async () => {
    general = await api.generalGet();
  });
</script>

{#if general && sources}
  <section>
    <h2>搜索框</h2>
    <div class="card">
      <div class="row">
        <div class="label">
          <span>{label}</span>
          <span class="hint">{hint}</span>
        </div>
        <input
          type="checkbox"
          class="switch"
          checked={sources[source]}
          onchange={(e) => patch({ sources: { ...sources!, [source]: e.currentTarget.checked } })}
        />
      </div>
      {@render extra?.()}
    </div>
    <p class="note">{note}</p>
  </section>

  {@render children?.(general, patch)}
{/if}
