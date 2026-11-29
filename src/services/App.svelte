<script lang="ts">
  import { onMount } from "svelte";
  import ServiceList from "./ServiceList.svelte";
  import { closeOnEscape, onOpen } from "../lib/toolWindow";
  import Toast from "../lib/Toast.svelte";

  let list = $state<ReturnType<typeof ServiceList> | null>(null);

  onMount(() => {
    // 再次被打开时重新读一遍（服务状态可能已经变了）
    const offOpen = onOpen("services", () => list?.load());
    const offKeys = closeOnEscape("services");
    return () => {
      offOpen();
      offKeys();
    };
  });
</script>

<main>
  <div class="bar"><span class="title">服务控制台</span></div>
  <div class="body"><ServiceList bind:this={list} /></div>
  <Toast />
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
    height: var(--h-bar);
    padding: 0 var(--sp-4);
    border-bottom: 1px solid var(--border);
  }

  .title {
    font-size: var(--fs-md);
    font-weight: var(--fw-medium);
  }

  .body {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    padding: var(--sp-3) var(--sp-2);
  }
</style>
