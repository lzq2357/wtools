<script lang="ts">
  /**
   * 要点两下的危险按钮：第一下变成「取消 / 确认 X」，第二下才真执行。
   *
   * 删私钥、删标签、清空历史这类动作撤不回来，又恰好和「替换」「改名」挨在一起，
   * 一次点击就执行太容易手滑。以前每个页面自己拿一个 `pendingDelete` 状态写一遍，
   * 三处写出了三个样子：有的灰按钮一点就删，有的自己换 danger 色。
   *
   * 鼠标移开就恢复：问句一直挂在那儿，下次扫到这一行会以为自己点过了。
   */
  let {
    label = "删除",
    confirm = "确认删除",
    plain = true,
    onConfirm,
  }: {
    /** 平时显示的字 */
    label?: string;
    /** 问出来之后那个按钮上的字 */
    confirm?: string;
    /**
     * 无边框。挨着别的按钮排成一列时用（删除不该和「编辑」抢视线）；
     * 自己占一格、周围没有别的按钮时传 false，不然看不出那是个按钮
     */
    plain?: boolean;
    onConfirm: () => void;
  } = $props();

  let asking = $state(false);
</script>

{#if asking}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <span class="btns" onmouseleave={() => (asking = false)}>
    <button class="btn" onclick={() => (asking = false)}>取消</button>
    <button
      class="btn danger"
      onclick={() => {
        asking = false;
        onConfirm();
      }}
    >
      {confirm}
    </button>
  </span>
{:else}
  <button class="btn remove" class:plain onclick={() => (asking = true)}>{label}</button>
{/if}

<style>
  .btns {
    display: flex;
    gap: var(--sp-1h);
    flex: none;
  }
</style>
