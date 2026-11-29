import { invoke } from "@tauri-apps/api/core";

export interface Item {
  id: string;
  title: string;
  subtitle: string;
  icon: string;
}

export interface HotkeyRow {
  id: string;
  title: string;
  module: string;
  accelerator: string | null;
  error: string | null;
}

export type ClipKind = "text" | "image" | "files";

/** 搜索框呼出时，按剪贴板内容匹配到的功能建议 */
export interface ClipSuggestion {
  kind: ClipKind;
  preview: string;
  items: Item[];
}
export type ClipFilter = "all" | "text" | "image" | "files" | "favorite";

export interface ClipItem {
  id: number;
  kind: ClipKind;
  title: string;
  meta: string;
  source_app: string | null;
  favorite: boolean;
  tags: string[];
  used_at: number;
  has_ocr: boolean;
  thumb: string | null;
  image: string | null;
  preview: string;
  more: boolean;
}

export interface ClipDetail {
  id: number;
  kind: ClipKind;
  text: string | null;
  truncated: boolean;
  image: string | null;
  files: string[];
}

export interface OcrToken {
  text: string;
  space: boolean;
  atomic: boolean;
}

export interface OcrResult {
  lines: { text: string; tokens: OcrToken[] }[];
}

export interface CustomAction {
  id: string;
  name: string;
  kind: "url" | "shell";
  template: string;
  applies_to: ClipKind[];
  output: "none" | "show" | "copy" | "paste";
}

/** 批量删除的结果 */
export interface DeleteResult {
  /** 真删掉的 */
  deleted: number;
  /** 库里没有这条内容 */
  missing: number;
  /** 空行、注释、自己重复的 */
  ignored: number;
}

/** 批量收藏的结果 */
export interface ImportResult {
  /** 新加进来的 */
  added: number;
  /** 本来就有，补上了收藏或标签 */
  updated: number;
  /** 本来就有，收藏和标签都齐了 */
  skipped: number;
  /** 空行、注释、自己重复的 */
  ignored: number;
}

export interface ClipboardSettings {
  enabled: boolean;
  max_items: number;
  max_days: number;
  actions: CustomAction[];
  layout: "single" | "dual";
  max_lines: number;
  data_dir: string;
  is_default_dir: boolean;
}

/** 工具窗口的标签，和 Rust 的 window::ToolWindow 一一对应 */
export type ToolLabel = "settings" | "json" | "toolbox" | "qr" | "services" | "unsign" | "shot";

/** 搜索框尺寸，由 Rust 统一下发——前端不再自己抄一份 */
export interface LauncherMetrics {
  search_width: number;
  clipboard_width: number;
  max_height: number;
}

export const api = {
  search: (query: string) => invoke<Item[]>("search", { query }),
  execute: (id: string) => invoke<void>("execute", { id }),
  hideLauncher: () => invoke<void>("hide_launcher"),
  openSettings: () => invoke<void>("open_settings"),
  listHotkeys: () => invoke<HotkeyRow[]>("list_hotkeys"),
  setHotkey: (id: string, accelerator: string | null) =>
    invoke<void>("set_hotkey", { id, accelerator }),
  suspendHotkeys: (suspend: boolean) => invoke<void>("suspend_hotkeys", { suspend }),
  setLauncherView: (view: string) => invoke<void>("set_launcher_view", { view }),
  launcherMetrics: () => invoke<LauncherMetrics>("launcher_metrics"),
  /** 关掉工具窗口（顺便记住它的大小和位置） */
  closeToolWindow: (label: ToolLabel) => invoke<void>("close_tool_window", { label }),
  /** 取走开窗参数：窗口刚建好时前端还没挂上监听，参数先存在 Rust 那边 */
  takePending: <T>(window: ToolLabel) => invoke<T | null>("take_pending", { window }),

  clipList: (query: string, filter: ClipFilter, tag: string | null, limit = 300) =>
    invoke<ClipItem[]>("clipboard_list", { query, filter, tag, limit }),
  clipTags: () => invoke<string[]>("clipboard_tags"),
  clipDetail: (id: number) => invoke<ClipDetail>("clipboard_detail", { id }),
  clipPaste: (ids: number[], paste: boolean) => invoke<void>("clipboard_paste", { ids, paste }),
  clipPasteText: (text: string, paste: boolean) =>
    invoke<void>("clipboard_paste_text", { text, paste }),
  clipDelete: (ids: number[]) => invoke<void>("clipboard_delete", { ids }),
  clipFavorite: (ids: number[], favorite: boolean) =>
    invoke<void>("clipboard_favorite", { ids, favorite }),
  clipSetTags: (id: number, tags: string[]) => invoke<void>("clipboard_set_tags", { id, tags }),
  clipClear: () => invoke<void>("clipboard_clear"),
  clipOcr: (id: number) => invoke<OcrResult>("clipboard_ocr", { id }),
  clipReveal: (id: number) => invoke<void>("clipboard_reveal", { id }),
  clipRunAction: (actionId: string, id: number) =>
    invoke<{ output: string | null; message: string | null }>("clipboard_run_action", {
      actionId,
      id,
    }),
  clipTestAction: (action: CustomAction) =>
    invoke<{ ok: boolean; message: string }>("clipboard_test_action", { action }),
  getClipboardSettings: () => invoke<ClipboardSettings>("clipboard_get_settings"),
  setClipboardSettings: (settings: ClipboardSettings) =>
    invoke<void>("clipboard_set_settings", { settings }),
  chooseClipboardDir: () => invoke<string | null>("clipboard_choose_dir"),
  /** 批量收藏：一行一条，存进来并设为收藏、打上标签 */
  bulkFavorite: (text: string, tag: string | null) =>
    invoke<ImportResult>("clipboard_bulk_favorite", { text, tag }),
  /** 批量删除：一行一条，按内容完全相同去找，找到就删 */
  bulkDelete: (text: string) => invoke<DeleteResult>("clipboard_bulk_delete", { text }),
  setClipboardDir: (dir: string | null) => invoke<string>("clipboard_set_dir", { dir }),

  generalGet: () => invoke<GeneralSettings>("general_get"),
  /** 改通用设置：只传要改的字段，返回改完之后的完整设置 */
  generalSet: (patch: GeneralPatch) => invoke<GeneralSettings>("general_set", { patch }),
  pluginList: () => invoke<PluginDef[]>("plugin_list"),
  pluginSave: (list: PluginDef[]) => invoke<void>("plugin_save", { list }),
  pluginTest: (plugin: PluginDef) => invoke<{ ok: boolean; message: string }>("plugin_test", { plugin }),

  servicesList: () => invoke<Service[]>("services_list"),
  servicesOp: (service: string, action: string) =>
    invoke<string>("services_op", { service, action }),
  servicesHost: () => invoke<string>("services_host"),
  setServicesHost: (path: string) => invoke<void>("services_set_host", { path }),

  unsignApps: () => invoke<AppEntry[]>("unsign_apps"),
  unsignFix: (path: string) => invoke<UnsignResult>("unsign_fix", { path }),

  rsaKeys: () => invoke<RsaKey[]>("rsa_keys"),
  rsaAddKey: (name: string, pem: string) => invoke<void>("rsa_add_key", { name, pem }),
  rsaDeleteKey: (name: string) => invoke<void>("rsa_delete_key", { name }),
  rsaCheckKey: (pem: string) => invoke<number | null>("rsa_check_key", { pem }),
  rsaImportPath: () => invoke<string>("rsa_import_path"),
  rsaKeyFile: () => invoke<string>("rsa_key_file"),
  rsaImportFile: (path: string) => invoke<RsaImport>("rsa_import_file", { path }),
  bookmarkFolders: () => invoke<BookmarkFolder[]>("bookmarks_folders"),
  bookmarkCount: () => invoke<number>("bookmarks_count"),
  setBookmarkBlacklist: (list: string[]) => invoke<void>("bookmarks_set_blacklist", { list }),
  bookmarkLimit: () => invoke<number>("bookmarks_limit"),
  setBookmarkLimit: (limit: number) => invoke<void>("bookmarks_set_limit", { limit }),
  /** 配置里的推荐（设置页编辑用） */
  launcherDefaults: () => invoke<Item[]>("launcher_defaults"),
  /** 呼出、还没输入时实际显示的那一屏：当下处境的条目 + 配置的推荐 */
  launcherItems: () => invoke<Item[]>("launcher_items"),

  autostartStatus: () => invoke<AutostartStatus>("autostart_status"),
  setAutostart: (enabled: boolean) => invoke<AutostartStatus>("autostart_set", { enabled }),
  openLoginItems: () => invoke<void>("autostart_open_settings"),

  enhanceGet: () => invoke<EnhanceState>("enhance_get"),
  enhanceSet: (config: EnhanceConfig) => invoke<EnhanceState>("enhance_set", { config }),
  enhanceRetry: () => invoke<EnhanceState>("enhance_retry"),
  enhanceImport: (feature: EnhanceFeature) =>
    invoke<{ state: EnhanceState; message: string }>("enhance_import", { feature }),
  enhanceRunningApps: () => invoke<RunningApp[]>("enhance_running_apps"),
  enhanceOpenAccessibility: () => invoke<void>("enhance_open_accessibility"),
  enhanceQuitOriginal: (bundleId: string) => invoke<void>("enhance_quit_original", { bundleId }),

  jsonOpen: (mode: JsonMode, text: string | null, right: string | null = null) =>
    invoke<void>("json_open", { mode, text, right }),
  jsonClipboardText: () => invoke<string | null>("json_clipboard_text"),

  clipSuggest: () => invoke<ClipSuggestion | null>("clipboard_suggest"),
  clipDropPayload: () => invoke<void>("clipboard_drop_payload"),

  toolboxConvert: (tab: string, input: string) =>
    invoke<ToolboxRow[]>("toolbox_convert", { tab, input }),
  toolboxCopy: (text: string) => invoke<void>("toolbox_copy", { text }),
  toolboxClipboard: () => invoke<string>("toolbox_clipboard"),

  qrSvg: (text: string) => invoke<string>("qr_svg", { text }),
  qrCopyPng: (base64: string) => invoke<void>("qr_copy_png", { base64 }),
  qrDecodeClipboard: () => invoke<string[]>("qr_decode_clipboard"),
  /** 用户取消选择时返回 null */
  qrDecodeFile: () => invoke<string[] | null>("qr_decode_file"),
};

export type JsonMode = "format" | "diff";

/** 用户自定义插件：一条配置就是一个命令 */
export interface PluginDef {
  id: string;
  title: string;
  subtitle: string;
  icon: string;
  keywords: string[];
  /** 触发词：输入 `<prefix> 内容` 时把「内容」作为输入 */
  prefix: string | null;
  /** 没有触发词时输入取自哪里 */
  input: "none" | "clipboard";
  kind: "url" | "shell";
  template: string;
  output: "none" | "copy" | "paste";
}

/** 开发工具箱里的一条结果 */
export interface ToolboxRow {
  label: string;
  value: string;
  /** 为 false 时是说明文字（比如 RSA 没解开的原因），不该让人去复制 */
  copyable: boolean;
}

/** 服务控制台里的一个服务 */
export interface Service {
  id: string;
  name: string;
  desc: string;
  note: string;
  running: boolean;
  pid: string | number | null;
  meta: string | null;
  error: string | null;
}

/** 应用程序目录里的一个应用 */
export interface AppEntry {
  name: string;
  path: string;
  /** 带着下载隔离标记，正是会被 Gatekeeper 拦的那种 */
  quarantined: boolean;
}

/** 绕过签名的处理结果 */
export interface UnsignResult {
  app: string;
  ok: boolean;
  message: string;
}

export interface RsaKey {
  name: string;
  valid: boolean;
  bits: number;
}

/** 导入结果：进来的给名字，跳过的只给条数 */
export interface RsaImport {
  added: string[];
  updated: string[];
  /** 已经存过了（给的是已有的那个名字） */
  skipped: string[];
  /** 值不像私钥、或解析不了，跳过的行数 */
  ignored: number;
}

export interface BookmarkFolder {
  /** 完整路径，如 `书签栏/工作/文档` */
  path: string;
  /** 直接放在这个文件夹里的条数 */
  count: number;
  /** 含子文件夹的总条数 */
  total: number;
  /** 自己在黑名单里 */
  blocked: boolean;
  /** 父文件夹被屏蔽 */
  inherited: boolean;
}

export interface GeneralSettings {
  tray_icon: boolean;
  /** 只对这么多秒内复制的内容给建议，0 为不限 */
  suggest_seconds: number;
  /** 隐藏后保留现场的秒数，0 为每次呼出都从头开始 */
  resume_seconds: number;
  /** 进入功能视图后，切换应用不自动收起搜索框 */
  keep_open_in_view: boolean;
  /** 呼出搜索框、还没输入时推荐哪些功能（命令 ID，顺序即展示顺序） */
  launcher_defaults: string[];
}

/** 要改的通用设置：只写要动的字段。加一个开关不再需要加一条命令 */
export type GeneralPatch = Partial<{
  tray_icon: boolean;
  suggest_seconds: number;
  resume_seconds: number;
  keep_open_in_view: boolean;
  launcher_defaults: string[];
}>;

export interface AutostartStatus {
  enabled: boolean;
  needs_approval: boolean;
  app_path: string;
}

export type EnhanceFeature = "stats" | "scroll" | "input_source" | "switcher" | "music_block";

export interface EnhanceConfig {
  stats: {
    enabled: boolean;
    cpu: boolean;
    memory: boolean;
    disk: boolean;
    net: boolean;
    fan: boolean;
    battery: boolean;
    hide_idle: boolean;
    interval: number;
  };
  scroll: { enabled: boolean; smooth: boolean; reverse: boolean; step: number; speed: number; duration: number };
  input_source: {
    enabled: boolean;
    default_source: string | null;
    remember_last: boolean;
    rules: { bundle_id: string; name: string; source: string | null }[];
    indicator: "off" | "switch" | "always";
    corner: "top-left" | "top-right" | "bottom-left" | "bottom-right";
    colors: Record<string, string>;
  };
  switcher: {
    enabled: boolean;
    modifier: "ctrl" | "alt" | "cmd";
    current_screen_only: boolean;
    show_minimized: boolean;
    show_hidden: boolean;
    excluded: string[];
  };
  music_block: { enabled: boolean };
}

export interface EnhanceState {
  config: EnhanceConfig;
  originals: { feature: EnhanceFeature; name: string; bundle_id: string; running: boolean; importable: boolean }[];
  accessibility: boolean;
  errors: Partial<Record<EnhanceFeature, string>>;
  sources: { id: string; name: string }[];
}

export interface RunningApp {
  bundle_id: string;
  name: string;
  /** wtools 自己（搜索框、设置等窗口） */
  own: boolean;
}
