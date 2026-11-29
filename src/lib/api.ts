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
  /** 自己起的名字，没起就是空串 */
  name: string;
  /** 粘贴前展开 {date} 这类占位符 */
  template: boolean;
}

/** 网页搜索的一个引擎 */
export interface WebEngine {
  /** 点名用的短关键字，如 g；可留空 */
  keyword: string;
  name: string;
  /** 搜索网址，{query} 会换成输入的词 */
  url: string;
}

export interface WebSettings {
  enabled: boolean;
  /** 没点名时也在结果最下面挂「用 X 搜索」 */
  fallback: boolean;
  /** 浏览器的应用名；空串是系统默认 */
  browser: string;
  engines: WebEngine[];
  /** 本机装了的浏览器 */
  browsers: string[];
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

/** 搜索时只在多大范围里找；各自 0 表示这一条不限 */
export interface SearchScope {
  /** 只在最近这么多条里找 */
  max_items: number;
  /** 只在最近这么多天里找 */
  max_days: number;
}

export interface ClipboardSettings {
  enabled: boolean;
  max_items: number;
  max_days: number;
  actions: CustomAction[];
  max_lines: number;
  data_dir: string;
  is_default_dir: boolean;
  search_scope: SearchScope;
}

/** 一个标签 + 它下面有多少条收藏 */
export interface TagCount {
  name: string;
  count: number;
}

/** 收藏的设置。和剪贴板分开：两边想看的行数不一样 */
export interface FavoritesSettings {
  max_lines: number;
  /** 收藏过的内容不再出现在剪贴板历史里 */
  hide_in_history: boolean;
  /** 只读：已收藏条数 */
  count: number;
  /** 只读：标签个数 */
  tags: number;
  search_scope: SearchScope;
}

/** 工具窗口的标签，和 Rust 的 window::ToolWindow 一一对应 */
export type ToolLabel = "settings" | "json" | "diff" | "toolbox" | "qr" | "services" | "unsign" | "shot";

/** 搜索框尺寸，由 Rust 统一下发——前端不再自己抄一份 */
export interface LauncherMetrics {
  search_width: number;
  max_height: number;
}

export const api = {
  search: (query: string) => invoke<Item[]>("search", { query }),
  /** 本地列表的模糊筛选（支持拼音）：传一列名字，回命中的下标，按分数排 */
  fuzzyFilter: (query: string, items: string[]) => invoke<number[]>("fuzzy_filter", { query, items }),
  /** `fresh`：能多开的窗口另开一扇（⌘回车），而不是唤起已有的 */
  execute: (id: string, fresh = false) => invoke<void>("execute", { id, fresh }),
  hideLauncher: () => invoke<void>("hide_launcher"),
  openSettings: () => invoke<void>("open_settings"),
  logPath: () => invoke<string>("log_path"),
  revealLog: () => invoke<void>("log_reveal"),
  searchCommands: () => invoke<SearchEntry[]>("search_commands"),
  searchApps: () => invoke<SearchEntry[]>("search_apps"),
  listHotkeys: () => invoke<HotkeyRow[]>("list_hotkeys"),
  setHotkey: (id: string, accelerator: string | null) =>
    invoke<void>("set_hotkey", { id, accelerator }),
  suspendHotkeys: (suspend: boolean) => invoke<void>("suspend_hotkeys", { suspend }),
  launcherMetrics: () => invoke<LauncherMetrics>("launcher_metrics"),
  /** 关掉工具窗口（顺便记住它的大小和位置） */
  closeToolWindow: (label: string) => invoke<void>("close_tool_window", { label }),
  /** 当前窗口切全屏，返回切换后是不是全屏 */
  /** 哪些命令支持 ⌘回车另开一扇 */
  multiCommands: () => invoke<string[]>("multi_commands"),
  toggleFullscreen: () => invoke<boolean>("toggle_tool_fullscreen"),
  isFullscreen: () => invoke<boolean>("is_tool_fullscreen"),
  /** 取走开窗参数：窗口刚建好时前端还没挂上监听，参数先存在 Rust 那边 */
  takePending: <T>(window: string) => invoke<T | null>("take_pending", { window }),

  clipList: (query: string, filter: ClipFilter, tag: string | null, limit = 300) =>
    invoke<ClipItem[]>("clipboard_list", { query, filter, tag, limit }),
  clipDetail: (id: number) => invoke<ClipDetail>("clipboard_detail", { id }),
  clipPaste: (ids: number[], paste: boolean) => invoke<void>("clipboard_paste", { ids, paste }),
  clipPasteText: (text: string, paste: boolean) =>
    invoke<void>("clipboard_paste_text", { text, paste }),
  clipDelete: (ids: number[]) => invoke<void>("clipboard_delete", { ids }),
  clipFavorite: (ids: number[], favorite: boolean) =>
    invoke<void>("clipboard_favorite", { ids, favorite }),
  clipSetTags: (id: number, tags: string[]) => invoke<void>("clipboard_set_tags", { id, tags }),
  /** 新建手写收藏（id 为 null）或修改已有的；text 传 null 表示不动正文。返回记录 id */
  favSave: (id: number | null, name: string, text: string | null, template: boolean) =>
    invoke<number>("favorites_save", { id, name, text, template }),
  webGetSettings: () => invoke<WebSettings>("web_get_settings"),
  webSetSettings: (settings: Omit<WebSettings, "browsers">) =>
    invoke<WebSettings>("web_set_settings", { settings }),
  /** 模板里能写的占位符：[写法, 说明] */
  favPlaceholders: () => invoke<[string, string][]>("favorites_placeholders"),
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
  getFavoritesSettings: () => invoke<FavoritesSettings>("favorites_get_settings"),
  clipTagCounts: () => invoke<TagCount[]>("clipboard_tag_counts"),
  /** 改名（to 非空）或删除（to 为 null）一个标签，返回改动了多少条 */
  clipRenameTag: (from: string, to: string | null) =>
    invoke<number>("clipboard_rename_tag", { from, to }),
  setFavoritesSettings: (settings: FavoritesSettings) =>
    invoke<void>("favorites_set_settings", { settings }),
  setClipboardSettings: (settings: ClipboardSettings) =>
    invoke<void>("clipboard_set_settings", { settings }),
  chooseClipboardDir: () => invoke<string | null>("clipboard_choose_dir"),
  /** 批量收藏：一行一条，存进来并设为收藏、打上标签 */
  bulkFavorite: (text: string, tag: string | null) =>
    invoke<ImportResult>("clipboard_bulk_favorite", { text, tag }),
  /** 批量删除：一行一条，按内容完全相同去找，找到就删 */
  setClipboardDir: (dir: string | null) => invoke<string>("clipboard_set_dir", { dir }),

  generalGet: () => invoke<GeneralSettings>("general_get"),
  /** 改通用设置：只传要改的字段，返回改完之后的完整设置 */
  generalSet: (patch: GeneralPatch) => invoke<GeneralSettings>("general_set", { patch }),

  servicesList: () => invoke<Service[]>("services_list"),
  servicesOp: (service: string, action: string) =>
    invoke<string>("services_op", { service, action }),
  /** 服务自己的操作：get_config / save_config / logs / status / refresh_key … */
  servicesCall: (service: string, action: string, text?: string) =>
    invoke<ServiceReply>("services_call", { service, action, text: text ?? null }),
  servicesHost: () => invoke<string>("services_host"),
  setServicesHost: (path: string) => invoke<void>("services_set_host", { path }),
  chooseServicesHost: () => invoke<string | null>("services_choose_host"),

  unsignApps: () => invoke<AppEntry[]>("unsign_apps"),
  unsignFix: (path: string) => invoke<UnsignResult>("unsign_fix", { path }),

  rsaKeys: () => invoke<RsaKey[]>("rsa_keys"),
  rsaAddKey: (name: string, pem: string) => invoke<void>("rsa_add_key", { name, pem }),
  rsaDeleteKey: (name: string) => invoke<void>("rsa_delete_key", { name }),
  rsaCheckKey: (pem: string) => invoke<number | null>("rsa_check_key", { pem }),
  rsaImportPath: () => invoke<string>("rsa_import_path"),
  rsaKeyFile: () => invoke<string>("rsa_key_file"),
  rsaImportFile: (path: string) => invoke<RsaImport>("rsa_import_file", { path }),
  rsaChooseImportFile: () => invoke<string | null>("rsa_choose_import_file"),
  bookmarkFolders: () => invoke<BookmarkFolder[]>("bookmarks_folders"),
  bookmarkCount: () => invoke<number>("bookmarks_count"),
  setBookmarkBlacklist: (list: string[]) => invoke<void>("bookmarks_set_blacklist", { list }),
  bookmarkLimit: () => invoke<number>("bookmarks_limit"),
  setBookmarkLimit: (limit: number) => invoke<void>("bookmarks_set_limit", { limit }),
  /** 配置里的推荐（设置页编辑用） */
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

  jsonOpen: (text: string | null) => invoke<void>("json_open", { text }),
  jsonClipboardText: () => invoke<string | null>("json_clipboard_text"),
  /** 打开文本对比；两侧都给就左右各放一份，只给左侧则按「先填空的那边」处理 */
  diffOpen: (left: string | null, right: string | null = null) =>
    invoke<void>("diff_open", { left, right }),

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
  /** 这个服务自带哪几块面板：config 配置文件、logs 日志、tokens 网关 key / SSO */
  panels: string[];
  running: boolean;
  pid: string | number | null;
  meta: string | null;
  error: string | null;
}

/** 服务自己的操作回包。字段随操作而异，按面板取用 */
export interface ServiceReply {
  ok: boolean;
  message?: string;
  /** 配置内容或日志 */
  text?: string;
  running?: boolean;
  pid?: string | number | null;
  uptime?: string | null;
  meta?: string | null;
  /** litellm：网关里可用的模型 */
  models?: string[];
  /** litellm：打码后的网关 key 与更新时间 */
  key_masked?: string;
  key_updated?: string;
  /** litellm：SSO 凭证有效期 */
  sso_expires?: string;
  sso_expired?: boolean;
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
  /** 呼出搜索框、还没输入时推荐哪些功能（命令 ID，顺序即展示顺序） */
  launcher_defaults: string[];
  /** 搜索框里出现哪几类结果 */
  sources: SearchSources;
}

/** 搜索框的结果来源，每类可单独关掉 */
export interface SearchSources {
  /** 本机应用 */
  apps: boolean;
  /** 各功能的入口命令（JSON 格式化、截图……） */
  commands: boolean;
  bookmarks: boolean;
  /** 剪贴板历史的内容 */
  clipboard: boolean;
  /** 收藏的内容 */
  favorites: boolean;
  /** 不参与搜索的应用（.app 绝对路径） */
  hidden_apps: string[];
  /** 不参与搜索的功能命令（`模块ID:命令key`） */
  hidden_commands: string[];
}

/** 搜索框里能出现的一个条目，设置页用来逐个勾选 */
export interface SearchEntry {
  /** 应用是 .app 绝对路径，命令是 `模块ID:命令key` */
  id: string;
  title: string;
  subtitle: string;
  /** 命令的图标（emoji）；应用没有 */
  icon?: string;
}

/** 要改的通用设置：只写要动的字段。加一个开关不再需要加一条命令 */
export type GeneralPatch = Partial<{
  tray_icon: boolean;
  suggest_seconds: number;
  resume_seconds: number;
  launcher_defaults: string[];
  sources: SearchSources;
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
