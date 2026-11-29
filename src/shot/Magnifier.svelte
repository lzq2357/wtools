<script lang="ts">
  /**
   * 取色放大镜：跟着鼠标走，放大显示光标周围的像素，顺便报出当前这一点的颜色。
   *
   * 自己从底图画布上取样——它只读像素，和选区、标注那套状态没有关系，
   * 所以可以整块搬出来。取到的颜色通过 `pixel` 回传，C / ⇧C 复制颜色要用。
   */
  import type { Pt } from "./shapes";

  /** 放大窗口里横向显示多少个像素 */
  const N = 15;

  let {
    /** 底图的绘图上下文，取样和放大都从它来 */
    source,
    /** 截图的像素尺寸与缩放比 */
    info,
    cursor,
    visible,
    /** 右上角那行附加说明（选区尺寸） */
    note = "",
    pixel = $bindable({ hex: "#000000", rgb: "0, 0, 0" }),
  }: {
    source: CanvasRenderingContext2D | null;
    info: { width: number; height: number; lw: number; lh: number; scale: number };
    cursor: Pt;
    visible: boolean;
    note?: string;
    pixel?: { hex: string; rgb: string };
  } = $props();

  let canvas = $state<HTMLCanvasElement>();

  // 十字线用强调色：画布读不到 CSS 变量，这里把令牌 --accent 换算成 rgba
  const accentWash = (() => {
    const hex = getComputedStyle(document.documentElement)
      .getPropertyValue("--accent")
      .trim()
      .replace("#", "");
    const n = parseInt(hex.length === 6 ? hex : "0a66ff", 16);
    return `rgba(${n >> 16}, ${(n >> 8) & 255}, ${n & 255}, 0.35)`;
  })();

  const clamp = (v: number, lo: number, hi: number) => Math.min(Math.max(v, lo), hi);

  /** 放在光标右下角；贴边时翻到另一侧 */
  const pos = $derived.by(() => {
    const [w, h] = [136, 196];
    let x = cursor.x + 18;
    let y = cursor.y + 18;
    if (x + w > info.lw) x = cursor.x - w - 18;
    if (y + h > info.lh) y = cursor.y - h - 18;
    return { x, y };
  });

  const px = $derived(clamp(Math.floor(cursor.x * info.scale), 0, info.width - 1));
  const py = $derived(clamp(Math.floor(cursor.y * info.scale), 0, info.height - 1));

  // 光标动了就重新取样、重画
  $effect(() => {
    const [x, y] = [px, py];
    if (!canvas || !source) return;
    const d = source.getImageData(x, y, 1, 1).data;
    pixel = {
      hex:
        "#" +
        [d[0], d[1], d[2]]
          .map((v) => v.toString(16).padStart(2, "0"))
          .join("")
          .toUpperCase(),
      rgb: `${d[0]}, ${d[1]}, ${d[2]}`,
    };
    const m = canvas.getContext("2d")!;
    const cell = canvas.width / N;
    const sx = clamp(x - (N >> 1), 0, info.width - N);
    const sy = clamp(y - (N >> 1), 0, info.height - N);
    m.imageSmoothingEnabled = false;
    m.drawImage(source.canvas, sx, sy, N, N, 0, 0, canvas.width, canvas.height);
    // 十字线压在当前这一格上，红绿蓝都看得见
    const cx = (x - sx) * cell;
    const cy = (y - sy) * cell;
    m.fillStyle = accentWash;
    m.fillRect(0, cy, canvas.width, cell);
    m.fillRect(cx, 0, cell, canvas.height);
    m.strokeStyle = "#fff";
    m.lineWidth = 1.5;
    m.strokeRect(cx, cy, cell, cell);
  });
</script>

<div class="mag" class:off={!visible} style:left="{pos.x}px" style:top="{pos.y}px">
  <canvas bind:this={canvas} width="240" height="240"></canvas>
  <div class="mag-info">
    <div>{px}, {py}{note ? ` · ${note}` : ""}</div>
    <div class="swatch-row"><span class="swatch" style:background={pixel.hex}></span>{pixel.hex}</div>
    <div class="muted">RGB {pixel.rgb}</div>
    <div class="muted">C / ⇧C 复制颜色</div>
  </div>
</div>
