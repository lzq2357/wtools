<script lang="ts">
  /**
   * 网页搜索的设置：开关、用哪个浏览器、有哪些搜索引擎。
   *
   * 用法写在这一块的最上面——这个功能没有入口命令，全靠在搜索框里打关键字触发，
   * 不说清楚就没人知道它在。
   */
  import { onMount } from "svelte";
  import { api, type WebEngine, type WebSettings } from "../lib/api";
  import { fail } from "../lib/feedback.svelte";

  let cfg = $state<WebSettings | null>(null);

  onMount(() => api.webGetSettings().then((c) => (cfg = c), fail));

  /** 存一次。失败（比如网址里漏了 {query}）时界面上的输入留着，改对了再存 */
  async function save(patch: Partial<WebSettings> = {}) {
    if (!cfg) return;
    const next = { ...cfg, ...patch };
    cfg = next;
    try {
      const { browsers: _, ...settings } = next;
      const saved = await api.webSetSettings(settings);
      // 还没填完的空行后端不存，但界面上得留着让人接着填
      const blanks = next.engines.filter((e) => !e.name.trim() && !e.url.trim());
      cfg = { ...saved, engines: [...saved.engines, ...blanks] };
    } catch (e) {
      fail(e);
    }
  }

  function edit(i: number, field: keyof WebEngine, value: string) {
    if (!cfg) return;
    const engines = cfg.engines.map((e, j) => (j === i ? { ...e, [field]: value } : e));
    cfg = { ...cfg, engines };
  }

  /** 一行里名字和网址都填了才值得存；填到一半就存会被后端以「缺名字」打回来 */
  function commit(i: number) {
    const e = cfg?.engines[i];
    if (e && e.name.trim() && e.url.trim()) save();
  }

  const example = $derived.by(() => {
    const e = cfg?.engines.find((x) => x.keyword) ?? cfg?.engines[0];
    return e ? `${e.keyword || e.name.toLowerCase()} 要搜的词` : "g 要搜的词";
  });
</script>

{#if cfg}
  {@const c = cfg}
  <section>
    <h2>网页搜索</h2>
    <div class="card">
      <div class="row">
        <div class="label">
          <span>在搜索框里搜网页</span>
          <span class="hint">
            输入「<code>{example}</code>」回车，就在浏览器里搜。关键字或引擎名字开头都行
          </span>
        </div>
        <input type="checkbox" class="switch" checked={c.enabled} onchange={(e) => save({ enabled: e.currentTarget.checked })} />
      </div>
      <div class="row">
        <div class="label">
          <span>用哪个浏览器打开</span>
          <span class="hint">选的那个没装或打不开时，退回系统默认浏览器</span>
        </div>
        <select class="select" value={c.browser} disabled={!c.enabled} onchange={(e) => save({ browser: e.currentTarget.value })}>
          <option value="">系统默认</option>
          {#each c.browsers as b (b)}<option value={b}>{b}</option>{/each}
        </select>
      </div>
      <div class="row">
        <div class="label">
          <span>不写关键字也给出搜索项</span>
          <span class="hint">随便输点什么，结果最下面都挂着前两个引擎的「用 … 搜索」，本机没搜到时直接回车</span>
        </div>
        <input type="checkbox" class="switch" checked={c.fallback} disabled={!c.enabled} onchange={(e) => save({ fallback: e.currentTarget.checked })} />
      </div>
    </div>
  </section>

  <section>
    <h2>搜索引擎</h2>
    <div class="card engines" class:off={!c.enabled}>
      <div class="engine head">
        <span>关键字</span><span>名字</span><span>网址（<code>{"{query}"}</code> 会换成你输入的词）</span><span></span>
      </div>
      {#each c.engines as e, i (i)}
        <div class="engine">
          <input class="input sm" value={e.keyword} placeholder="如 g" spellcheck="false" oninput={(ev) => edit(i, "keyword", ev.currentTarget.value)} onchange={() => commit(i)} />
          <input class="input sm" value={e.name} placeholder="名字" spellcheck="false" oninput={(ev) => edit(i, "name", ev.currentTarget.value)} onchange={() => commit(i)} />
          <input class="input sm mono" value={e.url} placeholder={"https://example.com/search?q={query}"} spellcheck="false" oninput={(ev) => edit(i, "url", ev.currentTarget.value)} onchange={() => commit(i)} />
          <button class="btn sm" title="删除这个引擎" onclick={() => save({ engines: c.engines.filter((_, j) => j !== i) })}>删除</button>
        </div>
      {/each}
      <div class="engine foot">
        <button class="btn sm" onclick={() => (cfg = { ...c, engines: [...c.engines, { keyword: "", name: "", url: "" }] })}>
          添加引擎
        </button>
      </div>
    </div>
    <p class="note">按顺序排：不写关键字时挂出来的是最上面两个</p>
  </section>
{/if}

<style>
  code {
    font-family: var(--font-mono);
    font-size: var(--fs-xs);
    padding: 0 3px;
    border-radius: var(--r-xs);
    background: var(--hover);
  }

  .engines {
    padding: var(--sp-1h) var(--sp-3);
  }

  .engines.off {
    opacity: 0.55;
  }

  /* 四列对齐成一张表：关键字窄、名字中等、网址吃掉剩下的 */
  .engine {
    display: grid;
    grid-template-columns: 72px 120px 1fr auto;
    align-items: center;
    gap: var(--sp-2);
    padding: var(--sp-1) 0;
  }

  .engine.head {
    font-size: var(--fs-xs);
    color: var(--text-secondary);
  }

  .engine .input {
    width: 100%;
    min-width: 0;
  }

  .engine .mono {
    font-family: var(--font-mono);
    font-size: var(--fs-xs);
  }

  .engine.foot {
    grid-template-columns: auto;
    justify-content: start;
  }
</style>
