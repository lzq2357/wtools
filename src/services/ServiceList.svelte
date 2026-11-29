<script lang="ts">
  import { onMount } from "svelte";
  import { api, type Service } from "../lib/api";
  import { fail, notify } from "../lib/feedback.svelte";
  import ServiceDetail from "./ServiceDetail.svelte";

  /** 窗口和设置页共用这一份列表，省得两处各写一遍启停逻辑 */
  let { compact = false }: { compact?: boolean } = $props();

  let services = $state<Service[]>([]);
  /** 列表本身没读出来——这个要一直显示，不能当成一闪而过的提示 */
  let error = $state("");
  let loading = $state(true);
  /** 正在启停的服务 id，期间禁掉它的开关 */
  let busy = $state<string | null>(null);
  /** 打开了哪个服务的配置页；null 表示在列表上 */
  let openId = $state<string | null>(null);

  const opened = $derived(services.find((s) => s.id === openId) ?? null);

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

{#if opened}
  <!-- 服务自己的配置页：面板按它声明的 panels 出现 -->
  <ServiceDetail service={opened} onBack={() => { openId = null; load(); }} />
{:else}
<div class="head">
  {#if error}
    <span class="err">{error}</span>
  {:else if !loading}
    <span class="hint">{services.filter((s) => s.running).length} / {services.length} 个在运行</span>
  {/if}
  <span class="spacer"></span>
  <button class="btn sm" onclick={load} disabled={loading}>刷新</button>
</div>

<!-- 设置页里外面已经有一层分组框；独立窗口里自己带 -->
<div class="list" class:compact class:item-list={!compact && services.length > 0}>
  {#if loading && services.length === 0}
    <p class="empty">读取中…</p>
  {:else if services.length === 0 && !error}
    <p class="empty">没有发现任何服务</p>
  {:else}
    {#each services as s (s.id)}
      <!-- 整行可点：进这个服务的配置页。开关和重启自己吃掉点击，不会误触 -->
      <div
        class="item"
        class:clickable={s.panels.length > 0}
        role="button"
        tabindex="0"
        onclick={() => s.panels.length && (openId = s.id)}
        onkeydown={(e) => {
          if ((e.key === "Enter" || e.key === " ") && s.panels.length) {
            e.preventDefault();
            openId = s.id;
          }
        }}
      >
        <span class="dot" class:on={s.running}></span>
        <div class="text">
          <span class="name">{s.name}</span>
          <span class="meta">{s.error ?? s.meta ?? (s.running ? "运行中" : s.desc || "已停止")}</span>
        </div>
        {#if s.panels.length}
          <span class="hint panels">{s.panels.length} 块配置 ›</span>
        {/if}
        <button
          class="btn sm"
          onclick={(e) => { e.stopPropagation(); run(s, "restart"); }}
          disabled={busy !== null || !s.running}
        >
          重启
        </button>
        <input
          type="checkbox"
          class="switch"
          checked={s.running}
          disabled={busy !== null}
          onclick={(e) => e.stopPropagation()}
          onchange={() => run(s, s.running ? "stop" : "start")}
        />
      </div>
    {/each}
  {/if}
</div>

{/if}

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

  .item.clickable {
    cursor: default;
  }

  /* 平时不喧宾夺主，鼠标到了这一行才提示「这里能点进去」 */
  .panels {
    flex: none;
    font-size: var(--fs-xs);
    opacity: 0;
  }

  .item:hover .panels {
    opacity: 1;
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
</style>
