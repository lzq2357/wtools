<script lang="ts">
  import { onMount } from "svelte";
  import { api } from "../lib/api";
  import ServiceList from "./ServiceList.svelte";
  import { fail, notify } from "../lib/feedback.svelte";

  let host = $state("");
  let draft = $state("");

  async function loadHost() {
    host = await api.servicesHost();
    draft = host;
  }

  async function saveHost() {
    try {
      await api.setServicesHost(draft);
      await loadHost();
      notify(host ? "已保存" : "已改回自动查找，但没找到 host.py");
    } catch (e) {
      fail(e);
    }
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
  <h2>host.py 路径</h2>
  <div class="card">
    <div class="row">
      <div class="label">
        {#if host}
          <span class="hint">
            服务实现仍在 LeePlugin 那边，wtools 和 Chrome 插件共用同一份后端；
            在 services/ 下加新服务，两边都自动看得到
          </span>
        {:else}
          <span class="err">没找到 host.py，服务控制台暂时不可用</span>
        {/if}
      </div>
    </div>
    <div class="row sub">
      <input class="input" placeholder="留空则自动查找" bind:value={draft} />
      <button class="btn primary" onclick={saveHost}>保存</button>
    </div>
  </div>
</section>
