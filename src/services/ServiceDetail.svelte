<script lang="ts">
  /**
   * 单个服务的配置页。面板按服务自己声明的 `panels` 出现（host.py 的 META.panels）：
   * config = 配置文件、logs = 日志、tokens = 网关 key / SSO 凭证。
   *
   * 各面板的数据长什么样由 host.py 那边定，这里只按字段取用——
   * 那边加一个新服务，只要 panels 里写的是这几种，这里不用改。
   */
  import { onMount } from "svelte";
  import { api, type Service, type ServiceReply } from "../lib/api";
  import { fail, notify } from "../lib/feedback.svelte";

  let { service, onBack }: { service: Service; onBack: () => void } = $props();

  /** status 回包：比列表那行多出 models / key / SSO 这些服务自己的信息 */
  let status = $state<ServiceReply | null>(null);
  let busy = $state(false);
  /** 配置文件：loaded 是上次读到的原文，用来判断「改过没有」 */
  let config = $state("");
  let loaded = $state("");
  let configErr = $state("");
  let logs = $state("");
  let logsErr = $state("");
  let logBox = $state<HTMLPreElement>();

  const has = (p: string) => service.panels.includes(p);
  const dirty = $derived(config !== loaded);
  const running = $derived(status?.running ?? service.running);

  async function refreshStatus() {
    try {
      status = await api.servicesCall(service.id, "status");
    } catch (e) {
      status = { ok: false, message: String(e) };
    }
  }

  async function act(action: "start" | "stop" | "restart") {
    busy = true;
    try {
      notify(await api.servicesOp(service.id, action));
      await refreshStatus();
    } catch (e) {
      fail(e);
    } finally {
      busy = false;
    }
  }

  async function loadConfig() {
    try {
      const r = await api.servicesCall(service.id, "get_config");
      config = loaded = r.text ?? "";
      configErr = "";
    } catch (e) {
      configErr = String(e);
    }
  }

  async function saveConfig(restart: boolean) {
    busy = true;
    try {
      const r = await api.servicesCall(service.id, "save_config", config);
      loaded = config;
      notify(r.message ?? "已保存");
      if (restart) await act("restart");
    } catch (e) {
      // 校验失败（YAML 写错了之类）走这里，原文不动，继续改
      fail(e);
    } finally {
      busy = false;
    }
  }

  async function loadLogs() {
    try {
      const r = await api.servicesCall(service.id, "logs");
      logs = r.text?.trimEnd() || "（日志为空）";
      logsErr = "";
      // 日志是追加的，关心的总是最后几行
      await Promise.resolve();
      if (logBox) logBox.scrollTop = logBox.scrollHeight;
    } catch (e) {
      logsErr = String(e);
    }
  }

  /** token 面板上的四个按钮：刷新 / 测试 网关 key 与 SSO */
  async function tokenOp(action: string, label: string) {
    busy = true;
    try {
      const r = await api.servicesCall(service.id, action);
      notify(r.message ?? r.text ?? `${label}完成`);
      await refreshStatus();
    } catch (e) {
      fail(e);
    } finally {
      busy = false;
    }
  }

  /**
   * 退回列表。改了配置还没保存就先拦一下——
   * 退回去这个组件就销毁了，`config` 跟着没，改了半天的 YAML 无声消失
   */
  function back() {
    if (dirty) {
      notify("配置改过还没保存，先保存或点「还原」");
      return;
    }
    onBack();
  }

  /**
   * Esc 先退回列表，而不是直接关掉整个窗口；⌘S 保存配置。
   *
   * 都用捕获阶段：窗口那个通用的关窗监听是先挂上的，冒泡阶段轮不到这里
   */
  function onKey(e: KeyboardEvent) {
    // 对着一个文本编辑区，⌘S 是肌肉记忆，没有它就只能去点按钮
    if (has("config") && e.metaKey && e.key.toLowerCase() === "s") {
      e.preventDefault();
      e.stopPropagation();
      if (dirty && !busy) saveConfig(false);
      return;
    }
    if (e.key !== "Escape") return;
    e.preventDefault();
    back();
  }

  onMount(() => {
    refreshStatus();
    if (has("config")) loadConfig();
    if (has("logs")) loadLogs();
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  });
</script>

<div class="head">
  <button class="btn sm" onclick={back} title="Esc">‹ 返回</button>
  <span class="dot" class:on={running}></span>
  <strong>{service.name}</strong>
  <span class="hint grow">{status?.meta ?? service.meta ?? service.desc}</span>
  <button class="btn sm" onclick={() => act("restart")} disabled={busy || !running}>重启</button>
  <button class="btn sm" class:danger={running} class:primary={!running} disabled={busy}
    onclick={() => act(running ? "stop" : "start")}>
    {running ? "停止" : "启动"}
  </button>
</div>

<div class="panels">
  {#if service.note}
    <p class="note">{service.note}</p>
  {/if}

  {#if has("tokens")}
    <section>
      <h3>凭证</h3>
      {#if status?.models?.length}
        <div class="chips">
          {#each status.models as m (m)}<span class="chip">{m}</span>{/each}
        </div>
      {/if}
      {#if status?.key_masked}
        <div class="line">
          <span>网关 key <code>{status.key_masked}</code></span>
          {#if status.key_updated}<span class="hint">更新于 {status.key_updated}</span>{/if}
          <span class="grow"></span>
          <button class="btn sm" disabled={busy} onclick={() => tokenOp("refresh_key", "刷新网关 key")}>刷新</button>
          <button class="btn sm" disabled={busy} onclick={() => tokenOp("test_key", "测试网关 key")}>测试</button>
        </div>
      {/if}
      {#if status?.sso_expires}
        <div class="line">
          <span>SSO 凭证</span>
          {#if status.sso_expired}
            <span class="err">已过期（启动时自动续期）</span>
          {:else}
            <span class="hint">有效至 {status.sso_expires}</span>
          {/if}
          <span class="grow"></span>
          <button class="btn sm" disabled={busy} onclick={() => tokenOp("refresh_sso", "续期 SSO")}>续期</button>
          <button class="btn sm" disabled={busy} onclick={() => tokenOp("test_sso", "测试 SSO")}>测试</button>
        </div>
      {/if}
    </section>
  {/if}

  {#if has("config")}
    <section class="grow-section">
      <h3>
        配置
        {#if dirty}<span class="warn">· 改动未保存</span>{/if}
        <span class="grow"></span>
        <button class="btn sm" onclick={loadConfig} disabled={busy || !dirty}>还原</button>
        <button class="btn sm" onclick={() => saveConfig(false)} disabled={busy || !dirty} title="⌘S">
          保存
        </button>
        <button class="btn sm primary" onclick={() => saveConfig(true)} disabled={busy || !dirty}>
          保存并重启
        </button>
      </h3>
      {#if configErr}
        <p class="err">{configErr}</p>
      {:else}
        <textarea class="input mono cfg" bind:value={config} spellcheck="false"></textarea>
      {/if}
    </section>
  {/if}

  {#if has("logs")}
    <section class="grow-section">
      <h3>
        日志<span class="hint">（最近 120 行）</span>
        <span class="grow"></span>
        <button class="btn sm" onclick={loadLogs} disabled={busy}>刷新</button>
      </h3>
      {#if logsErr}
        <p class="err">{logsErr}</p>
      {:else}
        <pre class="log" bind:this={logBox}>{logs}</pre>
      {/if}
    </section>
  {/if}
</div>

<style>
  .head {
    display: flex;
    align-items: center;
    gap: var(--sp-2);
    padding: 0 var(--sp-3) var(--sp-2);
  }

  .grow {
    flex: 1;
    min-width: 0;
  }

  .head .hint {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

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

  .panels {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: var(--sp-3);
    padding: 0 var(--sp-3) var(--sp-3);
  }

  /* 配置和日志要尽量占满剩下的高度，别挤成一条缝 */
  .grow-section {
    flex: 1;
    min-height: 160px;
    display: flex;
    flex-direction: column;
  }

  h3 {
    display: flex;
    align-items: center;
    gap: var(--sp-1h);
    margin: 0 0 var(--sp-1h);
    font-size: var(--fs-sm);
    font-weight: var(--fw-medium);
    color: var(--text-secondary);
  }

  .warn {
    color: var(--warning);
  }

  .line {
    display: flex;
    align-items: center;
    gap: var(--sp-2);
    padding: var(--sp-1) 0;
    font-size: var(--fs-sm);
  }

  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: var(--sp-1);
    margin-bottom: var(--sp-1h);
  }

  /* 独立窗口里跟着容器撑开；设置页里父容器没有高度，靠 max-height 兜住——
     不然日志有多少行就撑多高，把下面的设置项全顶走 */
  .cfg,
  .log {
    flex: 1;
    min-height: 120px;
    max-height: 40vh;
    font-size: var(--fs-xs);
    line-height: 1.5;
    resize: none;
  }

  .log {
    margin: 0;
    padding: var(--sp-2);
    overflow: auto;
    white-space: pre-wrap;
    word-break: break-all;
    border: 1px solid var(--border);
    border-radius: var(--r-md);
    background: var(--surface);
    color: var(--text-secondary);
    font-family: var(--font-mono);
  }

  .note {
    margin: 0;
    font-size: var(--fs-sm);
    color: var(--text-secondary);
  }
</style>
