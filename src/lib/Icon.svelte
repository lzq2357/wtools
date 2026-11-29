<script lang="ts">
  /** 画一个共享图标。路径来自 lib/icons.ts，颜色跟着文字走 */
  import { ICONS } from "./icons";

  let {
    name,
    size = 16,
    width = 1.8,
  }: { name: string; size?: number; width?: number } = $props();
</script>

<svg
  viewBox="0 0 24 24"
  {width}
  height={size}
  style:width="{size}px"
  style:height="{size}px"
  fill="none"
  stroke="currentColor"
  stroke-width={width}
  stroke-linecap="round"
  stroke-linejoin="round"
  aria-hidden="true">{@html ICONS[name] ?? ""}</svg
>
