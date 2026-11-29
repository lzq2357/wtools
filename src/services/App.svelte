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

<main class="window">
  <div class="bar"><strong>服务控制台</strong></div>
  <div class="body"><ServiceList bind:this={list} /></div>
  <Toast />
</main>

<style>
  .body {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    padding: var(--sp-3);
  }
</style>
