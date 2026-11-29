<script lang="ts">
  import { onMount } from "svelte";
  import { api, type BookmarkFolder } from "../lib/api";
  import { fail, notify } from "../lib/feedback.svelte";
  import FolderTree, { type Node } from "./FolderTree.svelte";

  let folders = $state<BookmarkFolder[]>([]);
  let bookmarkCount = $state<number | null>(null);
  /** 读不出书签是常驻状态，留在界面上；一次性的失败走轻提示 */
  let loadError = $state("");
  /** 搜索结果里最多显示多少条书签：-1 全部，0 不搜书签 */
  let limit = $state(40);
  /** 展开着的文件夹路径 */
  let open = $state<Set<string>>(new Set());
  /**
   * 有没有做过「首次展开根节点」。
   *
   * 不能拿 `open.size === 0` 当「第一次加载」用——用户把树全收起来之后它也是 0，
   * 这时随便点一个开关都会触发重新读取，于是根节点又被展开一遍。
   */
  let expandedOnce = false;
  /** 正在读取：按钮要给出「在动」的反馈 */
  let loading = $state(false);
  /**
   * 保存失败时加一，用来把整棵树重挂一次。
   *
   * 开关是「点一下先动，再去保存」。保存失败后数据其实没变，Svelte 认为无需重绘，
   * 于是开关停在用户点出来的位置、显示一个假状态。重挂一次才能让它回到真实值。
   */
  let resyncSeq = $state(0);

  /**
   * 扁平的路径列表拼成树。后端按路径排序返回，父一定排在子前面，
   * 所以一趟就能挂好，不用先建索引再回头找父节点
   */
  const tree = $derived.by(() => {
    const byPath = new Map<string, Node>();
    const roots: Node[] = [];
    for (const folder of folders) {
      const cut = folder.path.lastIndexOf("/");
      const node: Node = {
        path: folder.path,
        name: cut < 0 ? folder.path : folder.path.slice(cut + 1),
        folder,
        children: [],
      };
      byPath.set(node.path, node);
      const parent = cut < 0 ? undefined : byPath.get(folder.path.slice(0, cut));
      (parent ? parent.children : roots).push(node);
    }
    return roots;
  });

  const blockedCount = $derived(folders.filter((f) => f.blocked).length);

  /** `announce` 为 true 时报一声结果（点「重新读取」用，自动刷新不吵） */
  async function loadBookmarks(announce = false) {
    loading = true;
    try {
      [folders, bookmarkCount, limit] = await Promise.all([
        api.bookmarkFolders(),
        api.bookmarkCount(),
        api.bookmarkLimit(),
      ]);
      loadError = "";
      // 第一次读到时把根展开，下面几层默认收着——50 个文件夹全摊开反而找不着
      if (!expandedOnce && folders.length) {
        expandedOnce = true;
        open = new Set(tree.map((n) => n.path));
      }
      if (announce) notify(`已重新读取 · ${bookmarkCount ?? 0} 条书签 · ${folders.length} 个文件夹`);
    } catch (e) {
      loadError = String(e);
      if (announce) fail(e);
    } finally {
      loading = false;
    }
  }

  function toggleOpen(path: string) {
    const next = new Set(open);
    if (!next.delete(path)) next.add(path);
    open = next;
  }

  function expandAll(on: boolean) {
    open = on ? new Set(folders.map((f) => f.path)) : new Set();
  }

  async function toggleFolder(path: string) {
    const next = folders
      .filter((f) => (f.path === path ? !f.blocked : f.blocked))
      .map((f) => f.path);
    try {
      await api.setBookmarkBlacklist(next);
      await loadBookmarks();
    } catch (e) {
      fail(e);
      // 没存进去，把开关扳回真实状态
      resyncSeq++;
    }
  }

  /** 条数即改即存。空着或填怪值时退回「全部」，不留一个说不清的状态 */
  async function saveLimit(raw: number | string) {
    const n = Math.trunc(Number(raw));
    limit = Number.isFinite(n) && n >= -1 ? n : -1;
    try {
      await api.setBookmarkLimit(limit);
    } catch (e) {
      fail(e);
    }
  }

  const limitHint = $derived(
    limit < 0 ? "显示全部命中的书签" : limit === 0 ? "不在搜索框里显示书签" : `最多显示 ${limit} 条`,
  );

  onMount(loadBookmarks);
</script>

  <header>
    <h1>书签</h1>
  </header>
  <section>
    <div class="card">
      <div class="row">
        <div class="label">
          <span>Chrome 书签搜索</span>
          {#if loadError}
            <span class="err">{loadError}</span>
          {:else}
            <span class="hint">
              已读取 {bookmarkCount ?? 0} 条书签。在搜索框直接输入关键词即可；
              空格分词顺序随意，词内用 / 表示「或」，支持拼音与英文缩写
            </span>
          {/if}
        </div>
        <button class="btn" onclick={() => loadBookmarks(true)} disabled={loading}>
          {loading ? "读取中…" : "重新读取"}
        </button>
      </div>
      <div class="row">
        <div class="label">
          <span>搜索结果里的书签条数</span>
          <span class="hint">{limitHint}；-1 表示全部，0 表示不搜书签</span>
        </div>
        <input
          class="input sm count"
          type="number"
          min="-1"
          step="1"
          value={limit}
          onchange={(e) => saveLimit(e.currentTarget.value)}
        />
      </div>
    </div>
  </section>
  <section>
    <div class="feature-head">
      <h2>
        不参与搜索的文件夹{folders.length ? ` · ${folders.length} 个` : ""}{blockedCount
          ? ` · 已屏蔽 ${blockedCount}`
          : ""}
      </h2>
      {#if folders.length}
        <span class="tree-actions">
          <button class="link" onclick={() => expandAll(true)}>全部展开</button>
          <button class="link" onclick={() => expandAll(false)}>全部收起</button>
        </span>
      {/if}
    </div>
    <div class="card">
      {#if folders.length === 0}
        <p class="empty">没有读到书签文件夹</p>
      {:else}
        {#key resyncSeq}
          <FolderTree nodes={tree} {open} onToggleOpen={toggleOpen} onToggleBlock={toggleFolder} />
        {/key}
      {/if}
    </div>
  </section>

<style>
  .tree-actions {
    display: flex;
    gap: var(--sp-3);
  }

  .count {
    width: 88px;
    flex: none;
    text-align: right;
    font-variant-numeric: tabular-nums;
  }
</style>
