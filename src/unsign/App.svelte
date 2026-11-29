<script lang="ts">
  import { onMount, tick } from "svelte";
  import { api, type AppEntry } from "../lib/api";
  import { fuzzy } from "../lib/fuzzy.svelte";
  import { closeOnEscape, onOpen } from "../lib/toolWindow";
  import Toast from "../lib/Toast.svelte";
  import { fail, notify } from "../lib/feedback.svelte";

  let apps = $state<AppEntry[]>([]);
  let query = $state("");
  /** 只看带隔离标记的：真正需要处理的往往就那么一两个，混在几百个里得自己找 */
  let onlyBlocked = $state(false);
  let loading = $state(true);
  /** 正在处理的应用路径 */
  let busy = $state<string | null>(null);
  let box = $state<HTMLInputElement>();

  // 支持拼音：应用名里中文不少（「腾讯会议」这种），一个字一个字敲太慢
  const found = fuzzy(
    () => apps,
    () => query,
    (a) => a.name,
  );
  const shown = $derived(onlyBlocked ? found.list.filter((a) => a.quarantined) : found.list);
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

<main class="window">
  <div class="bar">
    <input class="input sm" bind:this={box} bind:value={query} placeholder="筛选应用…" />
    <span class="spacer"></span>
    {#if blocked}
      <!-- 这行以前只是条死文案：说了「有 N 个」，却还得自己在几百行里把它们找出来 -->
      <button class="pill" class:on={onlyBlocked} onclick={() => (onlyBlocked = !onlyBlocked)}>
        {blocked} 个带着隔离标记
      </button>
    {/if}
    <button class="btn sm" onclick={load} disabled={loading}>刷新</button>
  </div>

  <div class="list">
    {#if loading && apps.length === 0}
      <p class="empty">读取应用列表…</p>
    {:else if shown.length === 0}
      <p class="empty">{onlyBlocked ? "没有带隔离标记的应用了" : "没有匹配的应用"}</p>
    {:else}
      <div class="item-list">
      {#each shown as app (app.path)}
        <div class="item">
          <div class="text">
            <span class="name">
              {app.name}
              {#if app.quarantined}<span class="badge">隔离</span>{/if}
            </span>
            <span class="meta path">{app.path}</span>
          </div>
          <button
            class="btn sm"
            class:primary={app.quarantined}
            onclick={() => fix(app)}
            disabled={busy !== null}
            title={busy && busy !== app.path ? "等上一个处理完——系统一次只弹一个密码框" : ""}
          >
            {busy === app.path ? "处理中…" : "绕过签名"}
          </button>
        </div>
      {/each}
      </div>
    {/if}
  </div>

  <Toast />

  <p class="foot">
    去掉下载隔离标记并用临时签名重签，解决「已损坏，无法打开」「来自身份不明的开发者」。
    改的是别人的应用包，系统会弹一次密码框
  </p>
</main>

<style>
  .bar .input {
    flex: none;
    width: 14em;
  }

  .list {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: var(--sp-3);
  }

  /* 路径用等宽字体，一屏扫下来层级对得齐 */
  .path {
    font-family: var(--font-mono);
    font-size: var(--fs-xs);
  }

  .foot {
    flex: none;
    padding: var(--sp-2) var(--sp-4);
    font-size: var(--fs-sm);
    color: var(--text-secondary);
    border-top: 1px solid var(--border);
  }
</style>
