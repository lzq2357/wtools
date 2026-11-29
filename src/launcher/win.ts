import { getCurrentWindow, LogicalSize } from "@tauri-apps/api/window";
import { api, type LauncherMetrics } from "../lib/api";

/**
 * 搜索框的尺寸由 Rust 下发（见 `src-tauri/src/window.rs`）：
 * 宽度以前在 tauri.conf.json、window.rs、这里各写一份，高度在这里和 window.rs 各写一份，
 * 靠注释提醒「需保持一致」。现在只有 Rust 那一份，这里拿到什么用什么。
 *
 * 兜底值只在第一次问到之前用一下（Rust 也拿不到屏幕信息时会给同样的数）。
 */
let metrics: LauncherMetrics = { search_width: 760, clipboard_width: 1080, max_height: 780 };

const win = getCurrentWindow();
let last = { width: 0, height: 0 };

/** 重新问一次尺寸：显示器可能换了（外接屏插拔、窗口挪到另一块屏） */
export async function refreshMetrics(): Promise<LauncherMetrics> {
  try {
    metrics = await api.launcherMetrics();
  } catch {
    /* 拿不到就继续用上一次的 */
  }
  return metrics;
}

export function widthOf(view: "search" | "clipboard"): number {
  return view === "clipboard" ? metrics.clipboard_width : metrics.search_width;
}

/** 剪贴板视图能用的最大高度——屏幕矮的时候由 Rust 夹过 */
export function maxHeight(): number {
  return metrics.max_height;
}

/** 调整搜索框窗口大小（宽高都没变则不重复调用） */
export function setSize(width: number, height: number) {
  if (width === last.width && height === last.height) return;
  last = { width, height };
  win.setSize(new LogicalSize(width, height));
}
