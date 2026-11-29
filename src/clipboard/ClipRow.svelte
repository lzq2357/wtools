<script lang="ts">
  /**
   * 剪贴板列表里的一行：图标、内容预览、来源时间等信息、收藏星标。
   *
   * 键盘操作统一在视图那一层处理，这里只管鼠标和自己的展示状态——
   * 包括「内容有没有被行数截断」：那要量了 DOM 才知道，量出来再告诉上层，
   * 上层的右键菜单据此决定要不要给「展开」。
   */
  import type { ClipItem } from "../lib/api";

  let {
    item,
    /** 多选里的第几个（从 0 开始）；-1 表示没被选中 */
    order,
    /** 光标在这一行 */
    cursor,
    /** 挑选模式：行首显示勾选框 */
    picking = false,
    /** 展开状态由上层统一管（关窗要清掉） */
    open,
    /** 展开后要显示的全文；没取到就用预览 */
    full,
    /** 收起时显示几行 */
    maxLines,
    /** ⌘N 的角标，没有就不显示 */
    nth,
    onClick,
    onDblClick,
    onContextMenu,
    onToggle,
    /** 点那颗星：收藏 / 取消收藏这一条 */
    onFavorite,
    onClipped,
  }: {
    item: ClipItem;
    order: number;
    cursor: boolean;
    picking?: boolean;
    open: boolean;
    full?: string;
    maxLines: number;
    nth?: number;
    onClick: (e: MouseEvent) => void;
    onDblClick: () => void;
    onContextMenu: (e: MouseEvent) => void;
    onToggle: () => void;
    onFavorite: () => void;
    onClipped: (clipped: boolean) => void;
  } = $props();

  let clipped = $state(false);

  /** 内容被行数截断了没有——截断了才值得给「展开」 */
  function watchClip(node: HTMLElement) {
    const check = () => {
      const over = node.scrollHeight > node.clientHeight + 1;
      if (over !== clipped) {
        clipped = over;
        onClipped(over);
      }
    };
    const ro = new ResizeObserver(check);
    ro.observe(node);
    check();
    return { destroy: () => ro.disconnect() };
  }

  function timeAgo(ts: number): string {
    const diff = Date.now() / 1000 - ts;
    if (diff < 60) return "刚刚";
    if (diff < 3600) return `${Math.floor(diff / 60)} 分钟前`;
    if (diff < 86400) return `${Math.floor(diff / 3600)} 小时前`;
    const d = new Date(ts * 1000);
    const days = Math.floor(diff / 86400);
    if (days === 1) return "昨天";
    if (days < 7) return `${days} 天前`;
    return `${d.getMonth() + 1}月${d.getDate()}日`;
  }

  const metaText = (i: ClipItem) =>
    i.kind === "text" ? `${i.meta} 字` : i.kind === "files" ? `${i.meta} 个文件` : i.meta;

  const fileName = (p: string) => p.split("/").filter(Boolean).pop() ?? p;
</script>

<!-- svelte-ignore a11y_click_events_have_key_events -->
<li
  role="option"
  aria-selected={cursor || order >= 0}
  class:cursor
  class:picked={order >= 0}
  onclick={onClick}
  ondblclick={onDblClick}
  oncontextmenu={onContextMenu}
>
  <span class="lead">
    {#if picking}
      <!-- 挑选模式：行首给个勾选框，点哪行选哪行 -->
      <span class="box" class:on={order >= 0}>{order >= 0 ? "✓" : ""}</span>
    {:else if order >= 0}
      <span class="order">{order + 1}</span>
    {:else if item.kind === "image"}
      🖼
    {:else if item.kind === "files"}
      📁
    {:else}
      <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M5 6h14M5 12h14M5 18h9" /></svg>
    {/if}
  </span>
  <div class="main">
    {#if item.name}
      <!-- 起了名字的：名字在上，内容退成下面的预览 -->
      <div class="name">
        {item.name}{#if item.template}<span class="badge" title="粘贴时会替换占位符">模板</span>{/if}
      </div>
    {/if}
    {#if item.kind === "image"}
      <img
        class="img"
        class:open
        src={open ? item.image : item.thumb}
        alt=""
        draggable="false"
        style:max-height={open ? "none" : `${Math.max(maxLines, 2) * 20}px`}
      />
    {:else if item.kind === "files"}
      <div class="txt" class:open use:watchClip style:--lines={maxLines}>
        {#each item.preview.split("\n") as f (f)}<div title={f}>{fileName(f)}</div>{/each}
      </div>
    {:else}
      <div class="txt mono" class:open use:watchClip style:--lines={maxLines}>{open
          ? (full ?? item.preview)
          : item.preview}</div>
    {/if}
    <div class="meta">
      <span>{item.source_app ?? "未知来源"}</span>
      <span>{timeAgo(item.used_at)}</span>
      <span>{metaText(item)}</span>
      {#if item.template && !item.name}<span title="粘贴时会替换占位符">模板</span>{/if}
      {#each item.tags as t (t)}<span class="tag">#{t}</span>{/each}
      {#if item.kind === "image" || clipped || item.more || open}
        <button
          class="expand"
          onclick={(e) => {
            e.stopPropagation();
            onToggle();
          }}>{open ? "收起" : "展开"}</button
        >
      {/if}
    </div>
  </div>
  <span class="side">
    <!-- 空心星平时不显眼，鼠标移到这一行才浮出来；已收藏的实心星一直亮着 -->
    <button
      class="star"
      class:on={item.favorite}
      title={item.favorite ? "取消收藏（⌘S）" : "收藏（⌘S）"}
      onclick={(e) => {
        e.stopPropagation();
        onFavorite();
      }}
    >
      {item.favorite ? "★" : "☆"}
    </button>
    {#if nth !== undefined}<kbd class="nth">⌘{nth}</kbd>{/if}
  </span>
</li>

<style>
  /* 列表行：多选的已选、焦点栏光标、非焦点栏光标三种状态 */
  li {
    display: flex;
    align-items: flex-start;
    gap: var(--sp-3);
    padding: var(--sp-2) var(--sp-3);
    border-radius: var(--r-md);
  }

  li.picked {
    background: color-mix(in srgb, var(--selected) 60%, transparent);
  }

  li.cursor {
    background: var(--selected);
  }

  .box {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 15px;
    height: 15px;
    border: 1px solid var(--border-strong);
    border-radius: 3px;
    font-size: 10px;
    line-height: 1;
  }

  .box.on {
    border-color: var(--accent);
    background: var(--accent);
    color: var(--on-accent);
  }

  .lead {
    width: 22px;
    height: 20px;
    flex: none;
    display: grid;
    place-items: center;
    font-size: var(--fs-md);
  }

  .lead svg {
    width: 16px;
    height: 16px;
    fill: none;
    stroke: var(--text-secondary);
    stroke-width: 2;
    stroke-linecap: round;
  }

  .order {
    width: 20px;
    height: 20px;
    border-radius: var(--r-full);
    background: var(--accent);
    color: var(--on-accent);
    font-size: var(--fs-xs);
    display: grid;
    place-items: center;
  }

  .main {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: var(--sp-1);
  }

  .txt {
    font-size: var(--fs-md);
    line-height: 20px;
    white-space: pre-wrap;
    word-break: break-word;
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: var(--lines);
    line-clamp: var(--lines);
    overflow: hidden;
  }

  .txt.mono {
    font-family: var(--font-mono);
    font-size: var(--fs-sm);
  }

  .txt.open {
    display: block;
    -webkit-line-clamp: unset;
    line-clamp: unset;
    user-select: text;
    -webkit-user-select: text;
  }

  .img {
    align-self: flex-start;
    max-width: 100%;
    min-height: 32px;
    object-fit: contain;
    border-radius: var(--r-xs);
    background: repeating-conic-gradient(var(--hover) 0 25%, transparent 0 50%) 0 0 / 12px 12px;
  }

  .meta {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: var(--sp-1) var(--sp-3);
    font-size: var(--fs-xs);
    color: var(--text-secondary);
  }

  .tag {
    color: var(--accent);
  }

  .name {
    display: flex;
    align-items: center;
    gap: var(--sp-1h);
    font-size: var(--fs-md);
    font-weight: var(--fw-medium);
    margin-bottom: 2px;
  }

  .expand {
    margin-left: auto;
    height: 20px;
    padding: 0 var(--sp-2);
    border: 1px solid var(--border);
    border-radius: var(--r-full);
    background: var(--surface);
    color: var(--accent);
    font-size: var(--fs-xs);
    cursor: default;
  }

  .side {
    flex: none;
    display: flex;
    flex-direction: column;
    align-items: flex-end;
    gap: var(--sp-1);
    min-width: 24px;
  }

  .star {
    border: 0;
    padding: 0;
    background: none;
    cursor: default;
    line-height: 1;
    opacity: 0;
    color: var(--text-tertiary);
  }

  .star.on,
  li:hover .star {
    opacity: 1;
  }

  .star.on {
    color: var(--star);
    font-size: var(--fs-md);
  }

  .nth {
    background: none;
    padding: 0;
    color: var(--text-tertiary);
  }
</style>
