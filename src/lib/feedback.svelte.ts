/**
 * 轻提示：所有窗口共用的一条反馈通道。
 *
 * 以前每个窗口自己写一套：工具箱和二维码各有一份 `notify()` + 1600ms 计时器，
 * JSON 工具又是一份（成功 2200、失败 4000），剪贴板把错误塞进状态栏、
 * 顶掉整排快捷键提示而且永远不消失，绕过签名和设置页则是行内红字顶掉说明文字。
 * 同一句「已复制」在六个窗口里有六个样子。
 *
 * 这里只定两件事：**成功短、失败长**，并且都会自己消失。
 */

export type ToastKind = "info" | "error";

export interface Toast {
  /** 每次都换一个，重复内容也能重新触发动画 */
  seq: number;
  msg: string;
  kind: ToastKind;
}

/** 成功类提示停留的毫秒数：看一眼就够 */
const INFO_MS = 1800;
/** 失败类停留更久：错误信息通常更长，还可能要照着改 */
const ERROR_MS = 4200;

let current = $state<Toast | null>(null);
let timer: ReturnType<typeof setTimeout> | undefined;
let seq = 0;

/** 当前要显示的提示，没有就是 null */
export function toast(): Toast | null {
  return current;
}

function show(msg: string, kind: ToastKind) {
  const text = msg.trim();
  if (!text) return;
  clearTimeout(timer);
  current = { seq: ++seq, msg: text, kind };
  timer = setTimeout(dismiss, kind === "error" ? ERROR_MS : INFO_MS);
}

/** 操作成功了（「已复制」这类） */
export function notify(msg: string) {
  show(msg, "info");
}

/**
 * 操作失败了。直接把 catch 到的东西丢进来——
 * Tauri 的 invoke 抛出的是字符串，别处可能是 Error
 */
export function fail(e: unknown) {
  const msg =
    e instanceof Error ? e.message : typeof e === "string" ? e : String(e ?? "操作失败");
  show(msg, "error");
}

export function dismiss() {
  clearTimeout(timer);
  current = null;
}

/**
 * 包一个会失败的操作：成功了报一声，失败了把错误显示出来。
 * 返回操作是否成功，调用方需要分支时可以用
 */
export async function run(action: () => Promise<unknown>, ok?: string): Promise<boolean> {
  try {
    await action();
    if (ok) notify(ok);
    return true;
  } catch (e) {
    fail(e);
    return false;
  }
}
