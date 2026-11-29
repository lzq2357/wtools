<script lang="ts">
  import { onMount } from "svelte";
  import { api, type Service } from "../lib/api";
  import { fail, notify } from "../lib/feedback.svelte";

  /** 窗口和设置页共用这一份列表，省得两处各写一遍启停逻辑 */
  let { compact = false }: { compact?: boolean } = $props();

  let services = $state<Service[]>([]);
  /** 列表本身没读出来——这个要一直显示，不能当成一闪而过的提示 */
  let error = $state("");
  let loading = $state(true);
  /** 正在启停的服务 id，期间禁掉它的开关 */
  let busy = $state<string | null>(null);

  export async function load() {
    loading = true;
    try {
      services = await api.servicesList();
      error = "";
    } catch (e) {
      error = String(e);
    } finally {
      loading = false;
    }
  }

  async function run(s: Service, action: "start" | "stop" | "restart") {
    busy = s.id;
    try {
      // 启停的结果是一次性的反馈，用轻提示；列表随后刷新，状态看列表
      notify(await api.servicesOp(s.id, action));
      await load();
    } catch (e) {
      fail(e);
    } finally {
      busy = null;
    }
  }

  onMount(load);
</script>

<div class="head">
  {#if error}
    <span class="err">{error}</span>
  {:else if !loading}
    <span class="hint">{services.filter((s) => s.running).length} / {services.length} 个在运行</span>
  {/if}
  <span class="spacer"></span>
  <button class="btn sm" onclick={load} disabled={loading}>刷新</button>
</div>

<div class="list" class:compact>
  {#if loading && services.length === 0}
    <p class="empty">读取中…</p>
  {:else if services.length === 0 && !error}
    <p class="empty">没有发现任何服务</p>
  {:else}
    {#each services as s (s.id)}
      <div class="row">
        <span class="dot" class:on={s.running}></span>
        <div class="text">
          <span class="name">{s.name}</span>
          <span class="meta">{s.error ?? s.meta ?? (s.running ? "运行中" : s.desc || "已停止")}</span>
        </div>
        <button class="btn sm" onclick={() => run(s, "restart")} disabled={busy !== null || !s.running}>
          重启
        </button>
        <input
          type="checkbox"
          class="switch"
          checked={s.running}
          disabled={busy !== null}
          onchange={() => run(s, s.running ? "stop" : "start")}
        />
      </div>
    {/each}
  {/if}
</div>

<style>
  .head {
    display: flex;
    align-items: center;
    gap: var(--sp-2);
    padding: 0 var(--sp-3) var(--sp-2);
  }

  .list {
    overflow-y: auto;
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

  /* 运行状态一眼可见，不用去读那行小字 */
  .dot {
    flex: none;
    width: 8px;
    height: 8px;
    border-radius: var(--r-full);
    background: var(--border-strong);
  }

  .dot.on {
    background: var(--success);
  }

  .text {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }

  .name {
    font-size: var(--fs-md);
  }

  .meta {
    font-size: var(--fs-sm);
    color: var(--text-secondary);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
</style>
