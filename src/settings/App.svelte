<script lang="ts">
  import { onMount } from "svelte";
  import {
    api,
    type AutostartStatus,
    type GeneralPatch,
    type GeneralSettings,
    type HotkeyRow,
  } from "../lib/api";
  import { formatAccelerator, fromKeyboardEvent } from "../lib/hotkey";
  import * as prefs from "../lib/prefs";
  import { closeOnEscape } from "../lib/toolWindow";
  import Icon from "../lib/Icon.svelte";
  import Toast from "../lib/Toast.svelte";
  import { fail } from "../lib/feedback.svelte";
  import EnhanceTab from "./EnhanceTab.svelte";
  import AppsTab from "./AppsTab.svelte";
  import CommandsTab from "./CommandsTab.svelte";
  import ClipboardTab from "../clipboard/ClipboardTab.svelte";
  import FavoritesTab from "../favorites/FavoritesTab.svelte";
  import BookmarkTab from "../bookmarks/BookmarkTab.svelte";
  import RsaTab from "../rsa/RsaTab.svelte";
  import ServicesTab from "../services/ServicesTab.svelte";

  const LAUNCHER_TOGGLE = "launcher.toggle";

  let rows = $state<HotkeyRow[]>([]);
  let recording = $state<string | null>(null);

  type Tab =
    | "general"
    | "apps"
    | "commands"
    | "clipboard"
    | "favorites"
    | "bookmarks"
    | "services"
    | "rsa"
    | "enhance"
    | "hotkeys";
  /**
   * 图标名对应 lib/icons.ts 里的路径。
   *
   * 每一类「搜索框里出现什么」都归它自己那一页管：书签 / 剪贴板 / 收藏的开关
   * 在各自页的顶上，应用和功能各占一页、排在最后（配好基本不用再进去）。
   * 通用页只留跟搜索框本身有关的设置
   */
  const TABS: { id: Tab; name: string; icon: string }[] = [
    { id: "general", name: "通用", icon: "settings" },
    { id: "rsa", name: "解密", icon: "decrypt" },
    { id: "services", name: "服务", icon: "services" },
    { id: "bookmarks", name: "书签", icon: "bookmark" },
    { id: "clipboard", name: "剪贴板", icon: "clipboard" },
    { id: "favorites", name: "收藏", icon: "star" },
    { id: "enhance", name: "系统增强", icon: "enhance" },
    { id: "hotkeys", name: "快捷键", icon: "keyboard" },
    { id: "apps", name: "应用", icon: "apps" },
    { id: "commands", name: "功能", icon: "command" },
  ];
  const TAB_IDS = TABS.map((t) => t.id);
  let tab = $state<Tab>(prefs.pick("settings.tab", TAB_IDS, "general"));

  function switchTab(t: Tab) {
    if (recording) stopRecording();
    tab = t;
    prefs.set("settings.tab", t);
  }
  let errors = $state<Record<string, string>>({});
  let general = $state<GeneralSettings | null>(null);
  const SUGGEST_OPTIONS: [number, string][] = [
    [3, "3 秒内"],
    [5, "5 秒内"],
    [10, "10 秒内"],
    [30, "30 秒内"],
    [0, "不限时间"],
  ];

  const RESUME_OPTIONS: [number, string][] = [
    [0, "每次都从头开始"],
    [5, "5 秒"],
    [15, "15 秒"],
    [60, "1 分钟"],
    [300, "5 分钟"],
  ];

  /**
   * 改一项通用设置。
   *
   * 以前每项各有一个 handler（内容一模一样：try/catch + 再查一次设置），
   * 而且四个 handler 共用一个 `generalError`，却只在「菜单栏显示图标」那一行渲染——
   * 保存「保留现场」失败时，红字会出现在另一个开关底下。
   * 现在失败走轻提示，谁错了说的就是谁。
   */
  async function save(patch: GeneralPatch) {
    try {
      general = await api.generalSet(patch);
    } catch (e) {
      fail(e);
      // 没保存成功，把界面退回真实状态，免得开关停在用户以为生效的位置
      general = await api.generalGet();
    }
  }

  const numberOf = (e: Event) => Number((e.currentTarget as HTMLSelectElement).value);
  const checkedOf = (e: Event) => (e.currentTarget as HTMLInputElement).checked;

  const groups = $derived.by(() => {
    const map = new Map<string, HotkeyRow[]>();
    for (const r of rows) {
      if (!map.has(r.module)) map.set(r.module, []);
      map.get(r.module)!.push(r);
    }
    return [...map];
  });

  async function load() {
    rows = await api.listHotkeys();
  }

  async function startRecording(id: string) {
    if (recording) await stopRecording();
    recording = id;
    errors = { ...errors, [id]: "" };
    // 暂停全局快捷键，否则按下已绑定的组合会被系统直接拦截
    await api.suspendHotkeys(true);
  }

  async function stopRecording() {
    recording = null;
    await api.suspendHotkeys(false);
  }

  async function saveHotkey(id: string, accel: string | null) {
    recording = null;
    try {
      await api.setHotkey(id, accel);
      errors = { ...errors, [id]: "" };
    } catch (e) {
      // 快捷键的错误留在它那一行上：和某个具体绑定绑定在一起，不是一闪而过的提示
      errors = { ...errors, [id]: String(e) };
      await api.suspendHotkeys(false);
    }
    await load();
  }

  /**
   * 录制中这一下按键是要绑的组合，谁都不能碰；没在录就只管 ⌘数字切页签，
   * 关窗（Esc / ⌘W）交给 closeOnEscape——原先这里自己写了一份，结果漏了 ⌘W，
   * 别的工具窗口都能 ⌘W 关掉，唯独设置不行
   */
  /**
   * ⌘1…⌘9 切页签，第十个用 ⌘0——这个窗口里 ⌘0 没有别的用处（不是缩放）。
   * 再多就没数字可发了，第 11 项起只能用鼠标
   */
  const digitOf = (i: number) => (i < 10 ? (i + 1) % 10 : undefined);

  function onKeydown(e: KeyboardEvent) {
    if (!recording) {
      if (e.metaKey && /^[0-9]$/.test(e.key)) {
        const next = TABS.find((_, i) => digitOf(i) === Number(e.key));
        if (next) {
          e.preventDefault();
          switchTab(next.id);
        }
      }
      return;
    }
    e.preventDefault();
    e.stopPropagation();
    const id = recording;
    if (e.key === "Escape" && !e.metaKey && !e.altKey && !e.ctrlKey) {
      stopRecording();
      return;
    }
    if ((e.key === "Backspace" || e.key === "Delete") && !e.metaKey && !e.altKey && !e.ctrlKey) {
      if (id === LAUNCHER_TOGGLE) {
        errors = { ...errors, [id]: "呼出搜索框的快捷键不能为空" };
        stopRecording();
      } else {
        saveHotkey(id, null);
      }
      return;
    }
    const accel = fromKeyboardEvent(e);
    if (accel) saveHotkey(id, accel);
  }

  let autostart = $state<AutostartStatus | null>(null);
  /** 日志文件路径，设置页里显示出来好让人找得到 */
  let logFile = $state("");

  async function toggleAutostart(e: Event) {
    const want = checkedOf(e);
    try {
      autostart = await api.setAutostart(want);
    } catch (err) {
      fail(err);
      autostart = await api.autostartStatus();
    }
  }

  onMount(() => {
    const offKeys = closeOnEscape("settings", onKeydown);
    load();
    api.generalGet().then((g) => (general = g));
    api.autostartStatus().then((s) => (autostart = s));
    api.logPath().then((p) => (logFile = p));
    // 用户可能在系统设置里改过登录项，切回窗口时刷新
    const refresh = () => api.autostartStatus().then((s) => (autostart = s));
    window.addEventListener("focus", refresh);
    const cancel = () => recording && stopRecording();
    window.addEventListener("blur", cancel);
    return () => {
      offKeys();
      window.removeEventListener("blur", cancel);
      window.removeEventListener("focus", refresh);
    };
  });
</script>

<div class="layout">
<nav class="sidebar">
  {#each TABS as t, i (t.id)}
    {@const digit = digitOf(i)}
    <button
      class:on={tab === t.id}
      onclick={() => switchTab(t.id)}
      title={digit === undefined ? undefined : `⌘${digit}`}
    >
      <Icon name={t.icon} />
      {t.name}
    </button>
  {/each}
</nav>
<main>
{#if tab === "general"}
  <header>
    <h1>通用</h1>
  </header>
  {#if autostart}
    <section>
      <div class="card">
        <div class="row">
          <div class="label">
            <span>开机自动启动</span>
            {#if autostart.needs_approval}
              <span class="err">
                需要在系统设置中允许 wtools 登录时打开
                <button class="link" onclick={() => api.openLoginItems()}>打开登录项设置</button>
              </span>
            {:else if !autostart.app_path.startsWith("/Applications/")}
              <span class="err">当前运行的不是「应用程序」里的 wtools，开机将启动：{autostart.app_path}</span>
            {:else}
              <span class="hint">登录后在菜单栏常驻；也可以在「系统设置 → 通用 → 登录项」中管理</span>
            {/if}
          </div>
          <input
            type="checkbox"
            class="switch"
            checked={autostart.enabled || autostart.needs_approval}
            onchange={toggleAutostart}
          />
        </div>
      </div>
    </section>
  {/if}

  {#if general}
    <section>
      <div class="card">
        <div class="row">
          <div class="label">
            <span>在菜单栏显示图标</span>
            <span class="hint">
              关掉后用全局快捷键呼出搜索框；在访达或启动台里点一下 wtools 可以打开本设置窗口
            </span>
          </div>
          <input
            type="checkbox"
            class="switch"
            checked={general.tray_icon}
            onchange={(e) => save({ tray_icon: checkedOf(e) })}
          />
        </div>
        <div class="row">
          <div class="label">
            <span>剪贴板建议时效</span>
            <span class="hint">
              呼出搜索框时只对刚复制的内容给建议；更早以前复制的东西弹出来只是噪音
            </span>
          </div>
          <select
            class="select"
            value={general.suggest_seconds}
            onchange={(e) => save({ suggest_seconds: numberOf(e) })}
          >
            {#each SUGGEST_OPTIONS as [v, label] (v)}<option value={v}>{label}</option>{/each}
          </select>
        </div>
        <div class="row">
          <div class="label">
            <span>收起后保留现场</span>
            <span class="hint">
              这段时间内再呼出，还是上次的视图、查询和结果；超过了就从干净的搜索框开始
            </span>
          </div>
          <select
            class="select"
            value={general.resume_seconds}
            onchange={(e) => save({ resume_seconds: numberOf(e) })}
          >
            {#each RESUME_OPTIONS as [v, label] (v)}<option value={v}>{label}</option>{/each}
          </select>
        </div>
      </div>
    </section>

    <p class="note">
      搜索框里出现哪些东西、呼出时先显示哪几个功能，都在各自那一页管：
      应用、功能、书签、剪贴板、收藏
    </p>

    <section>
      <h2>排查问题</h2>
      <div class="card">
        <div class="row">
          <div class="label">
            <span>运行日志</span>
            <span class="hint path" title={logFile}>{logFile || "…"}</span>
            <span class="hint">
              截图卡住、快捷键没反应这类事后没法复现的问题，日志里记着每一步的耗时
            </span>
          </div>
          <button class="btn" onclick={() => api.revealLog()}>在访达中显示</button>
        </div>
      </div>
    </section>
  {/if}

{:else if tab === "apps"}
  <AppsTab />
{:else if tab === "commands"}
  <CommandsTab />
{:else if tab === "clipboard"}
  <ClipboardTab />

{:else if tab === "favorites"}
  <FavoritesTab />

{:else if tab === "bookmarks"}
  <BookmarkTab />

{:else if tab === "rsa"}
  <RsaTab />

{:else if tab === "services"}
  <ServicesTab />

{:else if tab === "enhance"}
  <EnhanceTab />

{:else}
  <header>
    <h1>快捷键</h1>
    <p>点击右侧按钮后按下组合键即可设置；Esc 取消，⌫ 清除。</p>
  </header>

  {#each groups as [module, list] (module)}
    <section>
      <h2>{module}</h2>
      <div class="card">
        {#each list as row (row.id)}
          {@const err = errors[row.id] || row.error}
          <div class="row">
            <div class="label">
              <span>{row.title}</span>
              {#if err}<span class="err">{err}</span>{/if}
            </div>
            <button
              class="btn hotkey"
              class:recording={recording === row.id}
              class:empty={!row.accelerator}
              onclick={() => (recording === row.id ? stopRecording() : startRecording(row.id))}
            >
              {#if recording === row.id}
                按下快捷键…
              {:else if row.accelerator}
                {formatAccelerator(row.accelerator)}
              {:else}
                未设置
              {/if}
            </button>
          </div>
        {/each}
      </div>
    </section>
  {/each}
{/if}
</main>

<Toast />
</div>
