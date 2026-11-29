<script lang="ts">
  import { onMount } from "svelte";
  import { api } from "../lib/api";
  import ServiceList from "./ServiceList.svelte";
  import { fail, notify } from "../lib/feedback.svelte";

  let host = $state("");

  async function loadHost() {
    host = await api.servicesHost();
  }

  async function save(path: string) {
    try {
      await api.setServicesHost(path);
      await loadHost();
      notify(host ? "已保存" : "已改回自动查找，但没找到 host.py");
    } catch (e) {
      fail(e);
    }
  }

  /** 选文件而不是敲路径：这个位置得先在访达里翻出来才知道 */
  async function choose() {
    const path = await api.chooseServicesHost().catch(() => null);
    if (path) await save(path);
  }

  onMount(loadHost);
</script>

<header>
  <h1>服务</h1>
</header>

<section>
  <div class="card">
    <ServiceList compact />
  </div>
</section>

<section>
  <h2>host.py 位置</h2>
  <div class="card">
    <div class="row">
      <div class="label">
        {#if host}
          <span class="hint path" title={host}>{host}</span>
          <span class="hint">
            服务实现仍在 LeePlugin 那边，wtools 和 Chrome 插件共用同一份后端；
            在 services/ 下加新服务，两边都自动看得到
          </span>
        {:else}
          <span class="err">没找到 host.py，服务控制台暂时不可用</span>
          <span class="hint">默认在 ~/workspace/LeePlugin/chrome/startup/host.py；放在别处就选一下</span>
        {/if}
      </div>
      <div class="btns">
        <button class="btn" onclick={choose}>选择文件…</button>
        <button class="btn" onclick={() => save("")}>自动查找</button>
      </div>
    </div>
  </div>
</section>

<style>
  .path {
    font-family: var(--font-mono);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
</style>
