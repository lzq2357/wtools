<script lang="ts">
  import { onMount, tick } from "svelte";
  import { api, type AppEntry } from "../lib/api";
  import { closeOnEscape, onOpen } from "../lib/toolWindow";
  import Toast from "../lib/Toast.svelte";
  import { fail, notify } from "../lib/feedback.svelte";

  let apps = $state<AppEntry[]>([]);
  let query = $state("");
  let loading = $state(true);
  /** 正在处理的应用路径 */
  let busy = $state<string | null>(null);
  let box = $state<HTMLInputElement>();

  const shown = $derived(
    query.trim()
      ? apps.filter((a) => a.name.toLowerCase().includes(query.trim().toLowerCase()))
      : apps,
  );
  const blocked = $derived(apps.filter((a) => a.quarantined).length);

  async function load() {
    loading = true;
    apps = await api.unsignApps();
    loading = false;
  }

  async function fix(app: AppEntry) {
    busy = app.path;
    try {
      const r = await api.unsignFix(app.path);
      const text = `${r.app}：${r.message}`;
      if (r.ok) {
        notify(text);
        await load();
      } else {
        fail(text);
      }
    } catch (e) {
      fail(e);
    } finally {
      busy = null;
    }
  }

  onMount(() => {
    tick().then(() => box?.focus());
    const offOpen = onOpen("unsign", load);
    const offKeys = closeOnEscape("unsign");
    return () => {
      offOpen();
      offKeys();
    };
  });
</script>

<main>
  <div class="bar">
    <input class="input sm" bind:this={box} bind:value={query} placeholder="筛选应用…" />
    <span class="spacer"></span>
    {#if blocked}
      <span class="hint">{blocked} 个应用带着隔离标记</span>
    {/if}
    <button class="btn sm" onclick={load} disabled={loading}>刷新</button>
  </div>

  <div class="list">
    {#if loading && apps.length === 0}
      <p class="empty">读取应用列表…</p>
    {:else if shown.length === 0}
      <p class="empty">没有匹配的应用</p>
    {:else}
      {#each shown as app (app.path)}
        <div class="row">
          <div class="text">
            <span class="name">
              {app.name}
              {#if app.quarantined}<span class="badge">隔离</span>{/if}
            </span>
            <span class="path">{app.path}</span>
          </div>
          <button class="btn sm primary" onclick={() => fix(app)} disabled={busy !== null}>
            {busy === app.path ? "处理中…" : "绕过签名"}
          </button>
        </div>
      {/each}
    {/if}
  </div>

  <Toast />

  <p class="foot">
    去掉下载隔离标记并用临时签名重签，解决「已损坏，无法打开」「来自身份不明的开发者」。
    改的是别人的应用包，系统会弹一次密码框
  </p>
</main>

<style>
  main {
    height: 100vh;
    display: flex;
    flex-direction: column;
    background: var(--bg);
  }

  .bar {
    flex: none;
    display: flex;
    align-items: center;
    gap: var(--sp-2);
    height: var(--h-bar);
    padding: 0 var(--sp-3);
    border-bottom: 1px solid var(--border);
  }

  .bar .input {
    flex: none;
    width: 14em;
  }

  .list {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: var(--sp-2) var(--sp-3);
  }

  .row {
    display: flex;
    align-items: center;
    gap: var(--sp-3);
    padding: var(--sp-2) var(--sp-3);
    border-radius: var(--r-md);
  }

  .row:hover {
    background: var(--hover);
  }

  .text {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }

  .name {
    display: flex;
    align-items: center;
    gap: var(--sp-2);
    font-size: var(--fs-md);
  }

  .path {
    font-size: var(--fs-sm);
    color: var(--text-secondary);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .foot {
    flex: none;
    padding: var(--sp-2) var(--sp-4);
    font-size: var(--fs-sm);
    color: var(--text-secondary);
    border-top: 1px solid var(--border);
  }
</style>
