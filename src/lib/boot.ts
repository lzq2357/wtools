import { mount, type Component } from "svelte";
import "../styles/base.css";
import "../styles/components.css";

/**
 * 每个窗口的启动流程：装上共用样式，开发模式下先挂 Tauri 模拟层，再挂载组件。
 *
 * 八个入口以前各抄一遍同样的十行（样式、模拟层、动态 import、mount），
 * 差别只有窗口自己的那个 css。
 *
 * `load` 必须是动态 import：有些模块在导入时就会碰 Tauri 接口，
 * 要等模拟层装好之后才能加载。
 */
export async function boot(load: () => Promise<{ default: Component<Record<string, never>> }>) {
  if (import.meta.env.DEV && !("__TAURI_INTERNALS__" in window)) {
    await import("../dev/tauriMock");
  }
  const { default: App } = await load();
  mount(App, { target: document.getElementById("app")!, props: {} });
}
