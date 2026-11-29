<script lang="ts">
  /**
   * 书签文件夹树：按 Chrome 里的层级展示，每一层能单独屏蔽。
   *
   * 以前是一串按字典序排的完整路径（「书签栏/工作/文档」这样 49 行），
   * 既看不出层级关系，也看不到那些「自己不直接放书签、只用来分类」的中间文件夹——
   * 而那种恰恰是最该整个屏蔽掉的。
   *
   * 屏蔽是沿着树往下继承的：父文件夹关掉，子文件夹跟着不参与搜索（开关置灰）。
   */
  import type { BookmarkFolder } from "../lib/api";
  // 自引用渲染下一层（Svelte 5 用自导入，svelte:self 已废弃）
  import FolderTree from "./FolderTree.svelte";

  export interface Node {
    /** 完整路径，黑名单里存的就是它 */
    path: string;
    /** 这一层自己的名字 */
    name: string;
    folder: BookmarkFolder;
    children: Node[];
  }

  let {
    nodes,
    depth = 0,
    open,
    onToggleOpen,
    onToggleBlock,
  }: {
    nodes: Node[];
    depth?: number;
    /** 展开着的路径 */
    open: Set<string>;
    onToggleOpen: (path: string) => void;
    onToggleBlock: (path: string) => void;
  } = $props();
</script>

{#each nodes as node (node.path)}
  {@const f = node.folder}
  {@const expanded = open.has(node.path)}
  <div class="row" style:--depth={depth}>
    <div class="label">
      <span class="name">
        {#if node.children.length}
          <button
            class="twisty"
            class:open={expanded}
            onclick={() => onToggleOpen(node.path)}
            aria-expanded={expanded}
            aria-label={expanded ? "收起" : "展开"}
          >
            <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M9 6l6 6-6 6" /></svg>
          </button>
        {:else}
          <span class="twisty"></span>
        {/if}
        <span class="folder-name">{node.name}</span>
        {#if node.children.length}
          <span class="badge">{node.children.length} 个子文件夹</span>
        {/if}
      </span>
      <span class="hint">
        {#if f.count && f.total > f.count}
          {f.count} 条 · 含子文件夹 {f.total} 条
        {:else if f.count}
          {f.count} 条
        {:else}
          {f.total} 条（都在子文件夹里）
        {/if}
        {#if f.blocked}· 已屏蔽（含子文件夹）{:else if f.inherited}· 父文件夹已屏蔽{/if}
      </span>
    </div>
    <input
      type="checkbox"
      class="switch"
      checked={!f.blocked && !f.inherited}
      disabled={f.inherited}
      title={f.inherited ? "父文件夹已屏蔽" : "参与搜索"}
      onchange={() => onToggleBlock(node.path)}
    />
  </div>
  {#if expanded && node.children.length}
    <FolderTree nodes={node.children} depth={depth + 1} {open} {onToggleOpen} {onToggleBlock} />
  {/if}
{/each}

<style>
  /* 层级靠缩进表达，每深一层多一个 --sp-4 */
  .row {
    padding-left: calc(var(--sp-4) + var(--depth) * var(--sp-4));
  }

  .name {
    display: flex;
    align-items: center;
    gap: var(--sp-1);
  }

  .folder-name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  /* 没有子文件夹的也占一格，名字才对得齐 */
  .twisty {
    flex: none;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 16px;
    height: 16px;
    padding: 0;
    border: 0;
    border-radius: var(--r-xs);
    background: none;
    color: var(--text-tertiary);
    cursor: pointer;
  }

  button.twisty:hover {
    background: var(--hover);
    color: var(--text);
  }

  .twisty svg {
    width: 12px;
    height: 12px;
    fill: none;
    stroke: currentColor;
    stroke-width: 2.4;
    stroke-linecap: round;
    stroke-linejoin: round;
    transition: transform var(--dur) var(--ease);
  }

  .twisty.open svg {
    transform: rotate(90deg);
  }

  .hint {
    padding-left: calc(16px + var(--sp-1));
  }
</style>
