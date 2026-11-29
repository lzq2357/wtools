import { listen } from "@tauri-apps/api/event";
import { api, type ToolLabel } from "./api";

/** Rust 在「窗口已经开着、又被要求打开一次」时发的事件（window::OPEN_EVENT） */
export const OPEN_EVENT = "tool:open";

/**
 * 工具窗口的通用按键：Esc 或 ⌘W 关窗。
 *
 * 每个工具窗口都要有这个行为，各自抄一遍迟早漏一个，所以收在这里。
 * 关窗走 Rust 的 `close_tool_window`：它会先把窗口的大小和位置记下来，
 * 下次打开还是这个样子（工具窗口关掉就销毁，不记就每次都回到默认尺寸）。
 *
 * 在 `onMount` 里调用，返回值直接当清理函数用：
 *
 * ```ts
 * onMount(() => closeOnEscape("json"));
 * ```
 *
 * `extra` 用于窗口自己的快捷键（如切页签），先于关窗判断执行；
 * 它调用了 `preventDefault` 就不再走关窗。
 */
export function closeOnEscape(label: ToolLabel, extra?: (e: KeyboardEvent) => void): () => void {
  const onKey = (e: KeyboardEvent) => {
    extra?.(e);
    if (e.defaultPrevented) return;
    const esc = e.key === "Escape";
    const cmdW = e.metaKey && !e.shiftKey && !e.altKey && e.key === "w";
    if (esc || cmdW) {
      e.preventDefault();
      api.closeToolWindow(label);
    }
  };
  window.addEventListener("keydown", onKey);
  return () => window.removeEventListener("keydown", onKey);
}

/**
 * 开窗参数：窗口刚建好的那一瞬间前端还没挂上监听，Rust 先把参数存着，
 * 这里负责「加载完取一次」+「之后每次被要求打开再取一次」。
 *
 * 以前 JSON、工具箱、二维码、截图各写了一份一模一样的 take + listen。
 */
export function onOpen<T>(label: ToolLabel, handle: (payload: T | null) => void): () => void {
  const take = async () => handle(await api.takePending<T>(label));
  take();
  const un = listen(OPEN_EVENT, take);
  return () => {
    un.then((f) => f());
  };
}
