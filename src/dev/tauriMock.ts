/**
 * 仅开发模式：在普通浏览器里打开页面时模拟 Tauri 接口，用假数据调试界面。
 * 在真实应用（存在 __TAURI_INTERNALS__）中不会加载。
 * 收藏 / 剪贴板历史的面板直接开 /clips.html、/clips.html?mode=clipboard。
 */
export {};

type Fn = (...args: any[]) => any;

const callbacks = new Map<number, Fn>();
const listeners: Record<string, number[]> = {};
let nextId = 1;
const now = Math.floor(Date.now() / 1000);

const svg = (w: number, h: number, color: string, label: string) =>
  `data:image/svg+xml;utf8,${encodeURIComponent(
    `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}"><rect width="100%" height="100%" fill="${color}"/><text x="50%" y="50%" font-size="${h / 8}" text-anchor="middle" fill="#fff" font-family="sans-serif">${label}</text></svg>`,
  )}`;

const longText = Array.from({ length: 12 }, (_, i) => `第 ${i + 1} 行：这是一段比较长的示例文本，用来测试按行数截断与展开。`).join("\n");

let clips: any[] = [
  { id: 1, kind: "text", title: "SELECT * FROM orders", meta: "120", source_app: "DataGrip", favorite: true, tags: ["SQL", "常用"], used_at: now - 30, has_ocr: false, thumb: null, image: null, preview: "SELECT o.id, o.amount, u.name\nFROM orders o\nJOIN users u ON u.id = o.user_id\nWHERE o.created_at > '{date}'\n  AND o.status = '{cursor}'\nORDER BY o.amount DESC\nLIMIT 100;", more: false, name: "订单查询", template: true },
  { id: 2, kind: "text", title: "长文本", meta: "420", source_app: "备忘录", favorite: false, tags: [], used_at: now - 300, has_ocr: false, thumb: null, image: null, preview: longText, more: false },
  { id: 3, kind: "image", title: "图片 1800×520", meta: "1800×520", source_app: "截图", favorite: false, tags: [], used_at: now - 3600, has_ocr: true, thumb: svg(480, 139, "#4c7bd9", "缩略图"), image: svg(1800, 520, "#2f5fc4", "原图 1800×520"), preview: "", more: false },
  { id: 4, kind: "files", title: "a.pdf 等 3 个文件", meta: "3", source_app: "访达", favorite: true, tags: ["工作"], used_at: now - 7200, has_ocr: false, thumb: null, image: null, preview: "/Users/me/Documents/合同/a.pdf\n/Users/me/Documents/合同/b.pdf\n/Users/me/Desktop/c.png", more: false },
  { id: 5, kind: "text", title: "https://example.com", meta: "28", source_app: "Chrome", favorite: false, tags: [], used_at: now - 86400 * 2, has_ocr: false, thumb: null, image: null, preview: "https://example.com/a?b=1&c=2", more: false },
  { id: 6, kind: "text", title: "{\"ok\":true}", meta: "11", source_app: "VS Code", favorite: true, tags: ["常用"], used_at: now - 86400 * 3, has_ocr: false, thumb: null, image: null, preview: "{\n  \"name\": \"wtools\",\n  \"ok\": true\n}", more: false },
];

let web: any = {
  enabled: true, fallback: true, browser: "Google Chrome",
  engines: [
    { keyword: "g", name: "Google", url: "https://www.google.com/search?q={query}" },
    { keyword: "b", name: "Bing", url: "https://www.bing.com/search?q={query}" },
    { keyword: "bd", name: "百度", url: "https://www.baidu.com/s?wd={query}" },
    { keyword: "gh", name: "GitHub", url: "https://github.com/search?q={query}" },
  ],
  browsers: ["Google Chrome", "Safari"],
};

// 系统增强（模拟）
let enhance: any = {
  stats: { enabled: true, cpu: true, memory: true, disk: false, net: true, fan: true, battery: true, hide_idle: false, interval: 2 },
  scroll: { enabled: true, smooth: true, reverse: true, step: 10, speed: 3, duration: 3.9 },
  input_source: {
    enabled: true,
    default_source: "com.tencent.inputmethod.wetype.pinyin",
    remember_last: false,
    rules: [{ bundle_id: "com.microsoft.edgemac", name: "Microsoft Edge", source: "com.tencent.inputmethod.wetype.pinyin" }],
    indicator: "always",
    corner: "bottom-right",
    colors: { "com.tencent.inputmethod.wetype.pinyin": "#5fc594" },
  },
  switcher: { enabled: true, modifier: "ctrl", current_screen_only: true, show_minimized: true, show_hidden: true, excluded: ["org.yuanli.utools"] },
  music_block: { enabled: true },
};
const enhanceState = () => ({
  config: enhance,
  originals: [
    { feature: "stats", name: "Stats", bundle_id: "eu.exelban.Stats", running: true, importable: true },
    { feature: "scroll", name: "Mos", bundle_id: "com.caldis.Mos", running: false, importable: true },
    { feature: "input_source", name: "Input Source Pro", bundle_id: "com.runjuu.Input-Source-Pro", running: false, importable: true },
    { feature: "input_source", name: "TypeRelay", bundle_id: "com.micky.typerelay", running: true, importable: false },
    { feature: "switcher", name: "AltTab", bundle_id: "com.lwouis.alt-tab-macos", running: false, importable: true },
    { feature: "music_block", name: "noTunes", bundle_id: "digital.twisted.noTunes", running: true, importable: false },
  ],
  accessibility: false,
  errors: { switcher: "需要「辅助功能」权限" },
  sources: [
    { id: "com.apple.keylayout.IrishExtended", name: "爱尔兰 – 扩展" },
    { id: "com.tencent.inputmethod.wetype.pinyin", name: "微信输入法" },
  ],
});

/** 通用设置：mock 里也存起来，设置页改完能看到效果 */
let general = {
  tray_icon: true,
  suggest_seconds: 3,
  resume_seconds: 5,
  launcher_defaults: ["clipboard:open", "screenshot:capture"],
  sources: {
    apps: true,
    commands: true,
    bookmarks: true,
    clipboard: false,
    favorites: false,
    hidden_apps: [] as string[],
    hidden_commands: [] as string[],
  },
};

const DEFAULT_ITEMS = [
  { id: "clipboard:open", title: "剪贴板历史", subtitle: "浏览、搜索并粘贴复制过的内容", icon: "📋" },
  { id: "screenshot:capture", title: "截图", subtitle: "框选区域后复制或保存", icon: "✂️" },
  { id: "json:format", title: "JSON 格式化", subtitle: "格式化 / 压缩 / 转义", icon: "🧾" },
];

/** 书签黑名单：mock 里也存着，屏蔽/取消屏蔽在浏览器里能看到真实效果 */
let blacklist: string[] = ["书签栏/temp"];

/** 开窗参数：一条通用命令按窗口标签取，和 Rust 的 window::take_pending 对应 */
const pending: Record<string, unknown> = {
  toolbox: { tab: "base64", text: "5L2g5aW9IHd0b29scw==" },
  qr: { tab: "make", text: "https://example.com" },
  json: null,
};

const handlers: Record<string, Fn> = {
  "plugin:event|listen": ({ event, handler }) => ((listeners[event] ||= []).push(handler), handler),
  "plugin:event|unlisten": () => null,
  "plugin:window|set_size": () => null,
  execute: (a) => console.log("[mock] execute", a),
  // 真的拼音匹配在 Rust 那边，模拟层只做个朴素的包含判断，够看界面了
  fuzzy_filter: ({ query, items }: { query: string; items: string[] }) =>
    items
      .map((name, i) => [name.toLowerCase(), i] as const)
      .filter(([name]) => name.includes(query.toLowerCase()))
      .map(([, i]) => i),
  toolbox_convert: ({ tab, input }: { tab: string; input: string }) =>
    input.trim()
      ? [
          { label: `${tab} 结果 1`, value: `${input} → 转换结果`, copyable: true },
          { label: `${tab} 结果 2`, value: "另一种形式", copyable: true },
        ]
      : [],
  toolbox_copy: (a) => console.log("[mock] toolbox_copy", a),
  toolbox_clipboard: () => "5L2g5aW9IHd0b29scw==",
  shot_touch: () => null,
  // 一张 2×2 的红色 PNG，够看出「图画上去了」
  pin_image: () =>
    Uint8Array.from(
      atob("iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAEElEQVR4nGP4z8AARAwQCgAf7gP9i18U1AAAAABJRU5ErkJggg=="),
      (c) => c.charCodeAt(0),
    ).buffer,
  pin_copy: () => null,
  hide_launcher: () => console.log("[mock] hide_launcher"),
  open_settings: () => console.log("[mock] open_settings"),
  // 真实的搜索搜不到就是空的，mock 也得能走到那条路上——「没有匹配的结果」那一屏
  // 以前在这里永远触发不到。z 开头当作搜不到
  search: ({ query }: { query: string }) =>
    query && !query.startsWith("z")
      ? [
          { id: "app:safari", title: "Safari 浏览器", subtitle: "/Applications/Safari.app", icon: "🧭" },
          { id: "cmd:json", title: "JSON 工具", subtitle: "格式化、转义、对比", icon: "🧩" },
          { id: "cmd:clip", title: "剪贴板历史", subtitle: "", icon: "📋" },
        ]
      : [],
  clipboard_drop_payload: () => console.log("[mock] clipboard_drop_payload"),
  clipboard_suggest: () => ({
    kind: "text",
    preview: '{"a":1,"b":[2,3]}',
    items: [
      { id: "clip:json-format", title: "JSON 格式化", subtitle: "用剪贴板内容", icon: "🧾" },
      { id: "clip:json-diff", title: "JSON 对比", subtitle: "剪贴板内容作为左侧", icon: "🔀" },
      { id: "clipboard:open", title: "剪贴板历史", subtitle: "浏览、搜索并粘贴复制过的内容", icon: "📋" },
    ],
  }),
  clipboard_get_settings: () => ({ enabled: true, max_items: 1000, max_days: 0, actions: [{ id: "up", name: "转为大写", kind: "shell", template: "tr", applies_to: ["text"], output: "show" }], max_lines: 4, data_dir: "/mock", is_default_dir: true, search_scope: { max_items: 500, max_days: 0 } }),
  clipboard_tag_counts: () =>
    Object.entries(
      clips.filter((c) => c.favorite).flatMap((c) => c.tags).reduce<Record<string, number>>((m, t) => ((m[t] = (m[t] ?? 0) + 1), m), {}),
    ).map(([name, count]) => ({ name, count })),
  clipboard_rename_tag: (a) => (console.log("[mock] clipboard_rename_tag", a), 2),
  favorites_get_settings: () => ({ max_lines: 8, hide_in_history: false, count: 12, tags: 3, search_scope: { max_items: 0, max_days: 0 } }),
  favorites_set_settings: (a) => console.log("[mock] favorites_set_settings", a),
  // 批量收藏：真的把行塞进 clips，收藏页能看到效果
  clipboard_bulk_favorite: ({ text, tag }: { text: string; tag: string | null }) => {
    const label = tag?.trim() || "";
    // 和 Rust 那边一致：行尾连着的 #标签归这一行；看着是绝对路径的当文件
    const parse = (line: string) => {
      const words = line.split(/\s+/);
      const tags: string[] = [];
      while (words.length > 1 && words[words.length - 1].startsWith("#") && words[words.length - 1].length > 1) {
        tags.unshift(words.pop()!.slice(1));
      }
      return { content: words.join(" "), tags };
    };
    const rows = [...new Set(text.split("\n").map((l) => l.trim()).filter((l) => l && !l.startsWith("#")))].map(parse);
    const ignored = text.split("\n").length - rows.length;
    let added = 0;
    let updated = 0;
    for (const { content, tags } of [...rows].reverse()) {
      const all = [...(label ? [label] : []), ...tags];
      const hit = clips.find((c) => c.preview === content);
      if (hit) {
        updated++;
        hit.favorite = true;
        for (const t of all) if (!hit.tags.includes(t)) hit.tags.push(t);
      } else {
        added++;
        const isFile = content.startsWith("/") || content.startsWith("~/");
        clips.unshift({
          id: Math.max(0, ...clips.map((c) => c.id)) + 1,
          kind: isFile ? "files" : "text", title: content, meta: isFile ? "1" : String(content.length),
          source_app: "批量导入", favorite: true, tags: all,
          used_at: Math.floor(Date.now() / 1000), has_ocr: false,
          thumb: null, image: null, preview: content, more: false,
        });
      }
    }
    return { added, updated, skipped: 0, ignored };
  },
  clipboard_list: ({ query, filter, tag }) =>
    clips
      .map((c) => ({ name: "", template: false, ...c }))
      .filter((c) => !query || c.preview.includes(query) || c.title.includes(query) || c.name.includes(query))
      .filter((c) => (filter === "favorite" ? c.favorite : filter && filter !== "all" ? c.kind === filter : true))
      .filter((c) => !tag || c.tags.includes(tag)),
  clipboard_detail: ({ id }) => {
    const c = clips.find((x) => x.id === id)!;
    return { id, kind: c.kind, text: c.preview, truncated: false, image: c.image, files: c.preview.split("\n") };
  },
  clipboard_favorite: ({ ids, favorite }) => {
    clips = clips.map((c) => (ids.includes(c.id) ? { ...c, favorite } : c));
  },
  web_get_settings: () => web,
  web_set_settings: ({ settings }) => (web = { ...web, ...settings }),
  favorites_placeholders: () => [
    ["{date}", "今天的日期，如 2026-12-13"],
    ["{time}", "现在的时间，如 16:30"],
    ["{datetime}", "日期和时间"],
    ["{clipboard}", "此刻剪贴板里的文本"],
    ["{cursor}", "粘贴后光标停在这里"],
  ],
  favorites_save: ({ id, name, text, template }) => {
    if (id == null) {
      id = Math.max(0, ...clips.map((c) => c.id)) + 1;
      clips = [
        { id, kind: "text", title: text, meta: String(text.length), source_app: "手写", favorite: true, tags: [],
          used_at: Math.floor(Date.now() / 1000), has_ocr: false, thumb: null, image: null, preview: text, more: false },
        ...clips,
      ];
    }
    clips = clips.map((c) =>
      c.id === id ? { ...c, name, template, favorite: true, ...(text != null ? { preview: text, title: text, meta: String(text.length) } : {}) } : c,
    );
    return id;
  },
  clipboard_set_tags: ({ id, tags }) => {
    clips = clips.map((c) => (c.id === id ? { ...c, tags, favorite: tags.length ? true : c.favorite } : c));
  },
  clipboard_delete: ({ ids }) => {
    clips = clips.filter((c) => !ids.includes(c.id));
  },
  clipboard_paste: (a) => console.log("[mock] paste", a),
  clipboard_paste_text: (a) => console.log("[mock] paste_text", a),
  "plugin:window|close": () => console.log("[mock] close window"),
  json_open: (a) => console.log("[mock] json_open", a),
  diff_open: (a) => console.log("[mock] diff_open", a),
  list_hotkeys: () => [{ id: "launcher.toggle", title: "呼出 / 隐藏搜索框", module: "wtools", accelerator: "Alt+Space", error: null }],
  autostart_status: () => ({ enabled: false, needs_approval: false, app_path: "/Applications/wtools.app" }),
  enhance_get: () => enhanceState(),
  enhance_set: ({ config }) => ((enhance = config), enhanceState()),
  enhance_retry: () => enhanceState(),
  enhance_import: ({ feature }) => ({ state: enhanceState(), message: `已导入（模拟）：${feature}` }),
  enhance_running_apps: () => [
    { bundle_id: "com.wtools.app", name: "wtools", own: true },
    { bundle_id: "com.google.Chrome", name: "Google Chrome", own: false },
    { bundle_id: "com.apple.Terminal", name: "终端", own: false },
    { bundle_id: "com.microsoft.edgemac", name: "Microsoft Edge", own: false },
  ],
  enhance_open_accessibility: () => null,
  enhance_quit_original: () => null,
  autostart_set: ({ enabled }) => ({ enabled, needs_approval: false, app_path: "/Applications/wtools.app" }),

  shot_image: () => fakeDesktop(shotInfo()),
  shot_show: () => null,
  shot_cancel: () => console.log("[mock] shot_cancel"),
  shot_copy: (png) => console.log("[mock] shot_copy", png?.byteLength ?? png?.length, "bytes"),
  shot_save: (png) => console.log("[mock] shot_save", png?.byteLength ?? png?.length, "bytes"),
  shot_text: (a) => console.log("[mock] shot_text", a),
  shot_ocr: async () => {
    await new Promise((r) => setTimeout(r, 600));
    const tok = (text: string, space = false, atomic = false) => ({ text, space, atomic });
    return { lines: [
      { text: "订单号：1234567890123456789", tokens: [tok("订单号"), tok("："), tok("1234567890123456789", false, true)] },
      { text: "联系电话 138-0013-8000", tokens: [tok("联系"), tok("电话"), tok("138-0013-8000", true, true)] },
      { text: "访问 https://example.com/a?b=1", tokens: [tok("访问"), tok("https://example.com/a?b=1", true, true)] },
    ] };
  },
  // 开窗参数：一条通用命令，按窗口标签取（截图那份由 __mockShot() 重新灌）
  take_pending: ({ window }: { window: string }) => {
    if (window === "shot") {
      const p = shotPending;
      shotPending = null;
      return p;
    }
    const p = pending[window] ?? null;
    pending[window] = null;
    return p;
  },
  launcher_metrics: () => ({ search_width: 760, max_height: 780 }),
  multi_commands: () => ["cmd:json", "clip:json-format", "clip:json-diff"],
  toggle_tool_fullscreen: () => true,
  is_tool_fullscreen: () => false,
  close_tool_window: (a) => console.log("[mock] close_tool_window", a),
  qr_svg: ({ text }: { text: string }) =>
    text.trim()
      ? '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 8 8"><rect width="8" height="8" fill="#fff"/><rect x="1" y="1" width="3" height="3"/><rect x="5" y="5" width="2" height="2"/></svg>'
      : "",
  qr_decode_clipboard: () => ["https://example.com/decoded"],
  qr_decode_file: () => ["https://example.com/from-file"],
  qr_copy_png: () => console.log("[mock] qr_copy_png"),
  log_path: () => "/Users/me/Library/Application Support/com.wtools.app/wtools.log",
  log_reveal: () => console.log("[mock] log_reveal"),
  search_commands: () => [
    { id: "clipboard:open", title: "剪贴板历史", subtitle: "浏览、搜索并粘贴复制过的内容", icon: "📋" },
    { id: "json:format", title: "JSON 格式化", subtitle: "格式化 / 压缩 / 转义", icon: "🧾" },
    { id: "diff:open", title: "文本对比", subtitle: "两段内容逐行对比", icon: "🔀" },
    { id: "screenshot:capture", title: "截图", subtitle: "框选区域后复制或保存", icon: "✂️" },
    { id: "codec:base64", title: "Base64 编解码", subtitle: "编码 / 解码", icon: "🔤" },
    { id: "qr:make-clipboard", title: "生成二维码", subtitle: "把剪贴板里的内容做成二维码", icon: "🔳" },
  ],
  search_apps: () =>
    ["Safari 浏览器", "腾讯会议", "日历", "备忘录", "访达", "终端", "Visual Studio Code",
     "系统设置", "预览", "音乐", "邮件", "地图", "照片", "计算器", "活动监视器"].map((title) => ({
      id: `/Applications/${title}.app`,
      title,
      subtitle: `/Applications/${title}.app`,
    })),
  general_get: () => general,
  general_set: ({ patch }: { patch: Record<string, unknown> }) => {
    console.log("[mock] general_set", patch);
    general = { ...general, ...patch };
    return general;
  },
  // 呼出那一屏：处境条目在前（mock 里固定给一条，模拟「人在访达里」）
  launcher_items: () => [
    { id: "finder:copy-path", title: "复制绝对路径", subtitle: "复制访达里选中文件的完整路径", icon: "📎" },
    ...general.launcher_defaults.map((id) => DEFAULT_ITEMS.find((i) => i.id === id)).filter(Boolean),
  ],
  services_list: () => [
    { id: "litellm", name: "LiteLLM 代理", desc: "本机代理 :4000", note: "鉴权 key 见配置 master_key", panels: ["tokens", "config", "logs"], running: true, pid: "9644", meta: "pid 9644 · 已运行 13-22:08", error: null },
    { id: "sftp-proxy", name: "SFTP/FTP 代理", desc: ":2222/:2121", note: "", panels: ["config", "logs"], running: false, pid: null, meta: null, error: null },
    { id: "mysql", name: "MySQL", desc: "127.0.0.1:3306", note: "", panels: ["logs"], running: false, pid: null, meta: null, error: null },
  ],
  services_op: (a) => (console.log("[mock] services_op", a), "操作完成"),
  services_call: ({ service, action, text }: any) => {
    if (action === "get_config") return { ok: true, text: `# ${service} 的配置\nmodel_list:\n  - model_name: gpt-4o\n` };
    if (action === "save_config") return (console.log("[mock] save_config", text), { ok: true, message: "已保存，重启后生效" });
    if (action === "logs") return { ok: true, text: Array.from({ length: 40 }, (_, i) => `2026-12-05 10:0${i % 10} INFO  ${service} 第 ${i + 1} 行日志`).join("\n") };
    if (action === "status") {
      const svc = (handlers.services_list(undefined) as any[]).find((s: any) => s.id === service);
      const base = { ok: true, running: svc?.running ?? false, pid: svc?.pid ?? null, meta: svc?.meta ?? null };
      return service === "litellm"
        ? { ...base, uptime: "13-22:08", models: ["gpt-4o", "claude-sonnet", "gemini"], key_masked: "sk-…a1b2", key_updated: "12-01 09:30", sso_expires: "12-06 18:00", sso_expired: false }
        : base;
    }
    return { ok: true, message: `${action} 完成` };
  },
  services_host: () => "~/workspace/LeePlugin/chrome/startup/host.py",
  services_set_host: (a) => console.log("[mock] services_set_host", a),
  unsign_apps: () => [
    { name: "某个下载的应用", path: "/Applications/某个下载的应用.app", quarantined: true },
    { name: "Safari", path: "/Applications/Safari.app", quarantined: false },
  ],
  unsign_fix: () => ({ app: "某个下载的应用.app", ok: true, message: "已去掉隔离标记并重新签名" }),
  rsa_keys: () => [{ name: "支付网关", valid: true, bits: 2048 }],
  rsa_add_key: (a) => console.log("[mock] rsa_add_key", a),
  rsa_delete_key: (a) => console.log("[mock] rsa_delete_key", a),
  rsa_check_key: (a: any) => (String(a?.pem ?? "").trim().length > 40 ? 2048 : null),
  rsa_import_path: () => "/Users/me/Desktop/keys.properties",
  rsa_key_file: () => "~/Library/Application Support/com.wtools.app/rsa-keys.json",
  rsa_import_file: () => ({ added: ["结算"], updated: [], skipped: ["支付网关"], ignored: 2 }),
  bookmarks_count: () => 782,
  // 按路径排序返回（父在子前面），和 Rust 的 bookmarks_folders 一致；
  // 「书签栏/工作」自己不直接放书签，只作为中间层级
  bookmarks_folders: () =>
    [
      { path: "书签栏", count: 3, total: 171 },
      { path: "书签栏/temp", count: 45, total: 45 },
      { path: "书签栏/temp/旧的", count: 12, total: 12 },
      { path: "书签栏/工作", count: 0, total: 120 },
      { path: "书签栏/工作/工具", count: 48, total: 48 },
      { path: "书签栏/工作/文档", count: 72, total: 72 },
      { path: "其他书签", count: 8, total: 8 },
    ].map((f) => ({
      ...f,
      // 屏蔽状态由黑名单算出来，和 Rust 一样会往下继承
      blocked: blacklist.includes(f.path.toLowerCase()),
      inherited:
        !blacklist.includes(f.path.toLowerCase()) &&
        blacklist.some((b) => f.path.toLowerCase().startsWith(b + "/")),
    })),
  bookmarks_set_blacklist: ({ list }: { list: string[] }) => {
    console.log("[mock] bookmarks_set_blacklist", list);
    blacklist = list.map((p) => p.toLowerCase());
  },
  bookmarks_limit: () => 40,
  bookmarks_set_limit: (a) => console.log("[mock] bookmarks_set_limit", a),
  json_clipboard_text: () =>
    '{"orderId":1234567890123456789,"user":{"name":"张三","tags":["vip",],},// 注释\n"items":[{"sku":"A1","price":12.5}],"raw":"{\\"nested\\":true}"}',
};

// 截图：生成一张假的桌面截图
const shotInfo = () => {
  const lw = innerWidth, lh = innerHeight, scale = devicePixelRatio || 1;
  return {
    seq: 1, ox: 0, oy: 0, mode: new URLSearchParams(location.search).get("mode") ?? "capture",
    width: Math.round(lw * scale), height: Math.round(lh * scale), lw, lh, scale,
    windows: [
      { x: 0, y: 0, w: lw, h: 26 },
      { x: 80, y: 70, w: Math.min(640, lw * 0.5), h: 420 },
      { x: lw * 0.55, y: 140, w: lw * 0.38, h: 360 },
    ],
  };
};
let shotPending: any = location.pathname.includes("shot") ? shotInfo() : null;
function fakeDesktop(info: any): ArrayBuffer {
  const c = document.createElement("canvas");
  c.width = info.width; c.height = info.height;
  const ctx = c.getContext("2d")!;
  ctx.scale(info.scale, info.scale);
  const g = ctx.createLinearGradient(0, 0, info.lw, info.lh);
  g.addColorStop(0, "#3a6ea5"); g.addColorStop(1, "#8e5ea2");
  ctx.fillStyle = g; ctx.fillRect(0, 0, info.lw, info.lh);
  ctx.fillStyle = "rgba(255,255,255,.85)"; ctx.fillRect(0, 0, info.lw, 26);
  ctx.fillStyle = "#222"; ctx.font = "13px -apple-system"; ctx.fillText("  文件   编辑   显示   窗口   帮助", 10, 17);
  info.windows.slice(1).forEach((w: any, i: number) => {
    ctx.fillStyle = "#fff"; ctx.fillRect(w.x, w.y, w.w, w.h);
    ctx.fillStyle = "#e8e8ea"; ctx.fillRect(w.x, w.y, w.w, 28);
    ["#ff5f57", "#febc2e", "#28c840"].forEach((col, k) => { ctx.fillStyle = col; ctx.beginPath(); ctx.arc(w.x + 16 + k * 20, w.y + 14, 6, 0, 7); ctx.fill(); });
    ctx.fillStyle = "#222"; ctx.font = "15px -apple-system";
    const lines = i === 0
      ? ["订单号：1234567890123456789", "联系电话 138-0013-8000", "访问 https://example.com/a?b=1", "金额 ¥1,234.56 元，日期 2026-11-24"]
      : ["The quick brown fox", "jumps over the lazy dog.", "wtools 截图 OCR 测试"];
    lines.forEach((l, k) => ctx.fillText(l, w.x + 20, w.y + 64 + k * 30));
  });
  return ctx.getImageData(0, 0, c.width, c.height).data.buffer;
}

const page = location.pathname.replace(/^\/|\.html$/g, "");
const label = page && page !== "index" ? page : "launcher";

(window as any).__TAURI_INTERNALS__ = {
  metadata: { currentWindow: { label }, currentWebview: { windowLabel: label, label } },
  transformCallback(cb: Fn) {
    const id = nextId++;
    callbacks.set(id, cb);
    return id;
  },
  unregisterCallback(id: number) {
    callbacks.delete(id);
  },
  convertFileSrc: (p: string) => p,
  async invoke(cmd: string, args: any) {
    const h = handlers[cmd];
    if (!h) {
      console.warn("[mock] 未模拟的命令", cmd, args);
      return null;
    }
    return h(args ?? {});
  },
};

(window as any).__mockShot = () => { shotPending = shotInfo(); (window as any).__mockEmit("shot:start", null); };
(window as any).__mockEmit = (event: string, payload: unknown) =>
  (listeners[event] ?? []).forEach((id) => callbacks.get(id)?.({ event, id, payload }));

// 收藏 / 剪贴板历史是各自的面板页面：/clips.html 和 /clips.html?mode=clipboard

// 取消事件监听时 @tauri-apps/api 会调用它
(window as any).__TAURI_EVENT_PLUGIN_INTERNALS__ = {
  unregisterListener(event: string, id: number) {
    listeners[event] = (listeners[event] ?? []).filter((x) => x !== id);
    callbacks.delete(id);
  },
};
