<script lang="ts">
  /**
   * 右键 / ⌘K 菜单。外观来自 components.css 的 `.menu`，这里负责定位、
   * 点外面关掉、以及把高亮项交还给调用方（键盘上下键仍由宿主视图统一处理，
   * 它那边本来就有一套按键路由）。
   */
  export interface MenuItem {
    id: string;
    name: string;
    /** 右侧的快捷键提示 */
    hint?: string;
    danger?: boolean;
    /** 在这一项之前画一条分隔线 */
    sep?: boolean;
    run: () => void;
  }

  let {
    items,
    x,
    y,
    active = $bindable(0),
    onClose,
  }: {
    items: MenuItem[];
    x: number;
    y: number;
    active?: number;
    onClose: () => void;
  } = $props();

  function pick(i: number) {
    const it = items[i];
    onClose();
    it?.run();
  }
</script>

<div
  class="backdrop"
  role="presentation"
  onclick={onClose}
  oncontextmenu={(e) => {
    e.preventDefault();
    onClose();
  }}
></div>
<div class="menu" role="menu" style:left="{x}px" style:top="{y}px">
  {#each items as it, i (it.id)}
    {#if it.sep && i > 0}<div class="hsep"></div>{/if}
    <button
      role="menuitem"
      class:active={i === active}
      class:danger={it.danger}
      onmousemove={() => (active = i)}
      onclick={() => pick(i)}
    >
      <span>{it.name}</span>
      {#if it.hint}<kbd>{it.hint}</kbd>{/if}
    </button>
  {/each}
</div>

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    z-index: 19;
  }

  .menu {
    position: fixed;
    z-index: 20;
  }
</style>
