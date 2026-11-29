/**
 * 撤销 / 重做：两摞快照，纯函数。
 *
 * 以前这三段逻辑直接写在截图组件里，和画布、选中态搅在一起，没法单独验。
 * 规则只有一条容易错：**做了新动作，重做那一摞就得清空**——否则撤销两步、
 * 画一笔、再按重做，会把早就不该存在的那一步接回来。
 */
export interface History<T> {
  /** 可以撤回到的状态，最近的在末尾 */
  past: T[];
  /** 撤销之后可以重做回去的状态，最近的在末尾 */
  future: T[];
}

export const emptyHistory = <T>(): History<T> => ({ past: [], future: [] });

/** 做了一个新动作：记下动作之前的状态，重做作废 */
export function record<T>(h: History<T>, before: T): History<T> {
  return { past: [...h.past, before], future: [] };
}

/** 撤销：返回新的历史和要回到的状态；没得撤返回 null */
export function undo<T>(h: History<T>, current: T): { history: History<T>; state: T } | null {
  if (!h.past.length) return null;
  return {
    history: { past: h.past.slice(0, -1), future: [...h.future, current] },
    state: h.past[h.past.length - 1],
  };
}

/** 重做：和撤销对称 */
export function redo<T>(h: History<T>, current: T): { history: History<T>; state: T } | null {
  if (!h.future.length) return null;
  return {
    history: { past: [...h.past, current], future: h.future.slice(0, -1) },
    state: h.future[h.future.length - 1],
  };
}
