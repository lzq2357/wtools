import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import { api, type ToolLabel } from "./api";

/**
 * 这扇窗自己的标签。
 *
 * 能多开的工具（JSON、文本对比、工具箱）第一扇叫 `json`，另开的叫 `json-2`……
 * 关窗、取开窗参数都得报自己的标签，报工具名的话另开的那扇会去关 / 抢第一扇的。
 * 浏览器里的开发模拟层没有窗口这回事，退回工具名
 */
export function selfLabel(tool: ToolLabel): string {
  try {
    return getCurrentWebviewWindow().label;
  } catch {
    return tool;
  }
}

/** 是不是这个工具的第一扇窗（另开的那几扇不是） */
export const isPrimary = (tool: ToolLabel) => selfLabel(tool) === tool;

/** Rust 在「窗口已经开着、又被要求打开一次」时发的事件（window::OPEN_EVENT） */
export const OPEN_EVENT = "tool:open";

/**
 * 工具窗口的通用按键：Esc 或 ⌘W 关窗，⌃⌘F 全屏。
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
export function closeOnEscape(tool: ToolLabel, extra?: (e: KeyboardEvent) => void): () => void {
  const label = selfLabel(tool);
  const onKey = (e: KeyboardEvent) => {
    extra?.(e);
    if (e.defaultPrevented) return;
    // ⌃⌘F 全屏，和点标题栏的绿色按钮是同一件事
    if (e.metaKey && e.ctrlKey && e.key.toLowerCase() === "f") {
      e.preventDefault();
      api.toggleFullscreen();
      return;
    }
    // 全屏时 Esc 先退全屏，再按一次才关窗——和系统里全屏应用的习惯一致。
    // 是不是全屏要现问：可能是点绿色按钮进的，这边记不住
    if (e.key === "Escape") {
      e.preventDefault();
      api.isFullscreen().then((full) => {
        if (full) api.toggleFullscreen();
        else api.closeToolWindow(label);
      });
      return;
    }
    if (e.metaKey && !e.shiftKey && !e.altKey && e.key === "w") {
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
export function onOpen<T>(tool: ToolLabel, handle: (payload: T | null) => void): () => void {
  const label = selfLabel(tool);
  const take = async () => handle(await api.takePending<T>(label));
  take();
  // 只听发给这扇窗的：全局监听的话，另开一扇时所有同类窗口都会被叫去「取参数」，
  // 取不到就各自去读剪贴板，把自己原来的内容冲掉
  let un: Promise<() => void>;
  try {
    un = getCurrentWebviewWindow().listen(OPEN_EVENT, take);
  } catch {
    un = Promise.resolve(() => {});
  }
  return () => {
    un.then((f) => f());
  };
}
