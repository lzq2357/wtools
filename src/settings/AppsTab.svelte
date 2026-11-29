<script lang="ts">
  import { onMount } from "svelte";
  import { api, type SearchEntry } from "../lib/api";
  import { fail } from "../lib/feedback.svelte";
  import SearchSourceRow from "./SearchSourceRow.svelte";
  import SourceList from "./SourceList.svelte";

  let apps = $state<SearchEntry[]>([]);

  onMount(async () => {
    try {
      apps = await api.searchApps();
    } catch (e) {
      fail(e);
    }
  });
</script>

<header>
  <h1>应用</h1>
  <p>搜应用名打开它，支持拼音和英文缩写；装了没在用的、名字和常用应用撞车的，在下面挡掉</p>
</header>

<SearchSourceRow
  source="apps"
  label="本机应用出现在搜索框里"
  hint="/Applications、系统应用和 ~/Applications 都会扫，装了新应用自动认"
>
  {#snippet children(general, patch)}
    <SourceList
      entries={apps}
      hidden={general.sources.hidden_apps}
      disabled={!general.sources.apps}
      onChange={(hidden) => patch({ sources: { ...general.sources, hidden_apps: hidden } })}
    />
  {/snippet}
</SearchSourceRow>
