/**
 * 窗口自己的小状态（记住上次停在哪个页签这种），存在 localStorage 里。
 *
 * 和 `config.json` 的分工：会影响行为、需要跨窗口生效、用户要在设置页里改的，
 * 走 Rust 的配置；只是「这个窗口上次什么样」的，留在本地就行，不值得走一趟 IPC。
 *
 * 以前设置页直接裸写 localStorage + try/catch，JSON 工具另有一套
 * `store.get/set`，工具箱和二维码干脆不记——三种做法。现在只有这一种。
 */

const PREFIX = "wtools.";

/** 超过这个长度就不存了，免得撑爆配额（JSON 工具会往里塞编辑器内容） */
const MAX_LENGTH = 2_000_000;

export function get(key: string, fallback = ""): string {
  try {
    return localStorage.getItem(PREFIX + key) ?? fallback;
  } catch {
    return fallback;
  }
}

export function set(key: string, value: string) {
  try {
    if (value.length > MAX_LENGTH) localStorage.removeItem(PREFIX + key);
    else localStorage.setItem(PREFIX + key, value);
  } catch {
    /* 隐私模式等情况下存不进去，不记就是了 */
  }
}

/** 取一个受限的枚举值：存的内容不在候选里（版本升级后改过名）就用默认值 */
export function pick<T extends string>(key: string, allowed: readonly T[], fallback: T): T {
  const v = get(key) as T;
  return allowed.includes(v) ? v : fallback;
}

export function flag(key: string, fallback: boolean): boolean {
  const v = get(key);
  return v === "" ? fallback : v === "1";
}

export function setFlag(key: string, value: boolean) {
  set(key, value ? "1" : "0");
}
