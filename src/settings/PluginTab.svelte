<script lang="ts">
  import { onMount } from "svelte";
  import { api, type PluginDef } from "../lib/api";
  import { fail, notify } from "../lib/feedback.svelte";

  let list = $state<PluginDef[]>([]);
  let editing = $state<PluginDef | null>(null);
  let isNew = $state(false);
  let testing = $state<{ ok: boolean; message: string } | "running" | null>(null);

  const KIND_LABELS = { url: "打开网址", shell: "运行命令" } as const;
  const INPUT_LABELS = { none: "不需要输入", clipboard: "剪贴板内容" } as const;
  const OUTPUT_LABELS = { none: "不处理", copy: "复制结果", paste: "粘贴结果" } as const;

  async function load() {
    list = await api.pluginList();
  }

  function create() {
    editing = {
      id: `p${Date.now().toString(36)}`,
      title: "",
      subtitle: "",
      icon: "🔌",
      keywords: [],
      prefix: null,
      input: "none",
      kind: "url",
      template: "https://www.google.com/search?q={text}",
      output: "none",
    };
    isNew = true;
    testing = null;
  }

  function edit(p: PluginDef) {
    editing = { ...p, keywords: [...p.keywords] };
    isNew = false;
    testing = null;
  }

  async function save(next: PluginDef[]) {
    try {
      await api.pluginSave(next);
      list = next;
      editing = null;
      notify("已保存，立即生效");
    } catch (e) {
      fail(String(e));
    }
  }

  function submit() {
    if (!editing) return;
    if (!editing.title.trim()) return fail("请填写名称");
    if (!editing.template.trim()) return fail(editing.kind === "url" ? "请填写网址" : "请填写命令");
    const next = isNew
      ? [...list, editing]
      : list.map((p) => (p.id === editing!.id ? editing! : p));
    save(next);
  }

  function remove(id: string) {
    save(list.filter((p) => p.id !== id));
  }

  async function test() {
    if (!editing) return;
    testing = "running";
    testing = await api.pluginTest(editing);
  }

  /** 关键词在界面上按逗号 / 空格分隔 */
  function setKeywords(value: string) {
    if (editing) editing.keywords = value.split(/[,，\s]+/).filter(Boolean);
  }

  onMount(load);
</script>

<header>
  <h1>插件</h1>
</header>

<section>
  <div class="card">
    <div class="row">
      <div class="label">
        <span>自己加命令，不用重新编译</span>
        <span class="hint">
          一条配置就是一个命令：能被搜索、能绑全局快捷键。只在按下回车时才执行，
          不影响搜索框的响应速度
        </span>
      </div>
      <button class="btn primary" onclick={create}>新建插件</button>
    </div>
  </div>
</section>

{#if list.length}
  <section>
    <div class="card">
      {#each list as p (p.id)}
        <div class="row">
          <div class="label">
            <span>{p.icon} {p.title}</span>
            <span class="hint">
              {KIND_LABELS[p.kind]}{p.prefix ? ` · 触发词 ${p.prefix}` : ""}
              {p.input === "clipboard" && !p.prefix ? " · 用剪贴板内容" : ""}
            </span>
          </div>
          <button class="btn" onclick={() => edit(p)}>编辑</button>
          <button class="btn danger" onclick={() => remove(p.id)}>删除</button>
        </div>
      {/each}
    </div>
  </section>
{:else}
  <section>
    <p class="empty">还没有插件</p>
  </section>
{/if}

{#if editing}
  <section>
    <h2>{isNew ? "新建插件" : "编辑插件"}</h2>
    <div class="card">
      <div class="row">
        <div class="label"><span>名称</span></div>
        <input class="input" placeholder="谷歌搜索" bind:value={editing.title} />
      </div>
      <div class="row">
        <div class="label"><span>图标</span><span class="hint">一个 emoji</span></div>
        <input class="input sm" bind:value={editing.icon} />
      </div>
      <div class="row">
        <div class="label">
          <span>搜索关键词</span>
          <span class="hint">逗号或空格分隔，用来提高搜索命中率</span>
        </div>
        <input
          class="input"
          placeholder="google, search, ss"
          value={editing.keywords.join(" ")}
          oninput={(e) => setKeywords(e.currentTarget.value)}
        />
      </div>
      <div class="row">
        <div class="label">
          <span>触发词</span>
          <span class="hint">填了之后，输入「触发词 内容」就把内容交给插件；留空则按名称搜索</span>
        </div>
        <input
          class="input sm"
          placeholder="g"
          value={editing.prefix ?? ""}
          oninput={(e) => editing && (editing.prefix = e.currentTarget.value.trim() || null)}
        />
      </div>
      <div class="row">
        <div class="label"><span>没有触发词时，输入取自</span></div>
        <select class="select" bind:value={editing.input}>
          {#each Object.entries(INPUT_LABELS) as [v, label] (v)}
            <option value={v}>{label}</option>
          {/each}
        </select>
      </div>
      <div class="row">
        <div class="label"><span>类型</span></div>
        <select class="select" bind:value={editing.kind}>
          {#each Object.entries(KIND_LABELS) as [v, label] (v)}
            <option value={v}>{label}</option>
          {/each}
        </select>
      </div>
      <div class="row">
        <div class="label">
          <span>{editing.kind === "url" ? "网址" : "命令"}</span>
          <span class="hint">
            {#if editing.kind === "url"}
              {"{text}"} 会被替换成输入内容（自动 URL 编码）
            {:else}
              输入内容通过标准输入和环境变量 WTOOLS_TEXT / WTOOLS_FILE 传入
            {/if}
          </span>
        </div>
      </div>
      <div class="row sub">
        <textarea class="input" rows={editing.kind === "url" ? 2 : 4} bind:value={editing.template}
        ></textarea>
      </div>
      {#if editing.kind === "shell"}
        <div class="row">
          <div class="label"><span>命令输出</span></div>
          <select class="select" bind:value={editing.output}>
            {#each Object.entries(OUTPUT_LABELS) as [v, label] (v)}
              <option value={v}>{label}</option>
            {/each}
          </select>
        </div>
      {/if}
      <div class="row">
        <div class="label">
          {#if testing === "running"}
            <span class="hint">检测中…</span>
          {:else if testing}
            <span class={testing.ok ? "ok" : "err"}>{testing.message}</span>
          {/if}
        </div>
        <button class="btn" onclick={test}>检测</button>
        <button class="btn" onclick={() => (editing = null)}>取消</button>
        <button class="btn primary" onclick={submit}>保存</button>
      </div>
    </div>
  </section>
{/if}
