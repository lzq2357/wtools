# wtools

轻量的 macOS 启动器工具箱。技术栈：Tauri 2 + Rust + Svelte 5，优先级：性能 > 功能 > 外观。

## 开发

```bash
pnpm install
pnpm tauri dev          # 开发模式
pnpm tauri build --bundles app   # 打包 .app（产物在 src-tauri/target/release/bundle/macos/）
pnpm release                     # 打包 → 安装到 /Applications → 重启 wtools
cd src-tauri && cargo test       # Rust 单测（加 -- --ignored --nocapture 可在本机真实扫描应用并打印搜索结果）
node --test src/json/core.test.ts src/shot/geometry.test.ts src/clipboard/menu.test.ts
                                 # 前端纯逻辑单测（Node 22.6+ 直接跑 TS）
```

浏览器调试界面（不启动 Tauri）：`pnpm dev` 后打开 http://localhost:1420 ，会自动加载 `src/dev/tauriMock.ts` 假数据；
控制台执行 `__mockEmit("launcher:show", "clipboard")`（或 `"favorites"`）切到对应视图；JSON 工具打开 http://localhost:1420/json.html ；
截图遮罩打开 http://localhost:1420/shot.html （加 `?mode=ocr` 为截图识别文字，控制台 `__mockShot()` 重新开始）。
模拟层只在开发模式加载，生产包不包含。

默认快捷键 `⌥Space` 呼出搜索框：刚复制的内容会挂在搜索框左边（默认只认 3 秒内复制的，设置 → 通用可调），
右边照常搜工具——搜到的工具回车时就拿这段内容当输入；不想带着它就点标签上的 × 或按退格；
不挂内容时，输入的内容本身也会被识别
（JSON / Java toString、网址、路径、Base64、时间戳、RSA 密文……）。
点搜索框左边的齿轮，或菜单栏图标 → 设置，都能打开设置窗口，可为任意命令绑定全局快捷键；
菜单栏图标可以隐藏（设置 → 通用），隐藏后在访达或启动台里点一下 wtools 即可打开设置窗口
（点菜单栏图标本身不会弹设置——两者系统事件相同，靠「菜单是否被拉开」区分）。
收起后默认保留现场 5 秒（设置 → 通用可调到 0 / 15 秒 / 1 分钟 / 5 分钟）：这段时间内再呼出，
还是上次那个视图、那段查询、那批结果；超时才回到干净的搜索框。
设置 → 通用还可以打开「进入功能后不自动收起」（进了剪贴板这类视图后切到别的应用也留着），
以及配置「搜索框推荐」——呼出、还没输入时显示哪些功能、按什么顺序。
菜单栏的系统监控左键直接打开设置窗口，右键弹出各项详细读数的菜单（底部有「退出 wtools」）；
可以开「风扇和电量只在异常时显示」，平时只占两格。
配置文件：`~/Library/Application Support/com.wtools.app/config.json`
剪贴板数据：`~/Library/Application Support/com.wtools.app/clipboard/`
截图需要「屏幕录制」权限，自动粘贴需要「辅助功能」权限。首次打包前运行一次 `pnpm setup-signing`，
在本机钥匙串创建自签名证书（「wtools Local Signing」），之后 `pnpm release` 自动用它签名，重新打包权限不会失效；
没有证书时用临时签名，每次打包后都要重新授权。

访达右键 →「服务」里有「复制绝对路径」「新建文本文件」（替代 Flicker，全程静默不弹框）；
这两项同样是 wtools 命令，可以在设置里绑全局快捷键。首次使用时系统会要一次「自动化」授权（允许 wtools 控制访达）。
真正的顶级右键菜单项需要 FinderSync 扩展（独立的扩展 target），这里用系统服务实现。

系统增强（设置 → 系统增强，每项单独开关、默认关闭）：系统监控（替代 Stats，菜单栏显示 CPU / 内存 / 磁盘 / 网速 / 风扇转速）、鼠标滚动（替代 Mos）、
输入法自动切换（替代 Input Source Pro / TypeRelay）、窗口切换（替代 AltTab）、阻止「音乐」自动打开（替代 noTunes）。
前四项可一键「从原应用导入设置」（TypeRelay、noTunes 除外）；
原应用仍在运行时设置页会提示，两者同时开启会重复生效（例如滚动反向被反转两次）。
滚动、输入法、窗口切换需要「辅助功能」权限；窗口切换读取窗口标题需要「屏幕录制」权限（截图已申请）。

## 设计规范

所有界面共用一套设计令牌和组件样式（`src/styles/base.css`、`src/styles/components.css`），规则见 [DESIGN.md](DESIGN.md)。新增界面只使用其中的变量和组件类。
一次性的「成功 / 失败」统一走轻提示（`src/lib/feedback.svelte.ts`），常驻的状态才写在界面上——两者不要混用。

## 经验总结

开发过程中的关键决策、踩过的坑、测试方法和资源数据见 [docs/01_wtools复盘.md](docs/01_wtools复盘.md)。

## 结构

```
src-tauri/src/
  lib.rs          启动流程：插件、状态、托盘、快捷键
  config.rs       配置读写（JSON，原子写入）：配置是唯一真相，模块不留镜像；
                  读取拿到的是 Arc（克隆只加引用计数），搜索框每次失焦都要读，深拷贝划不来；
                  插件、自定义操作逐条解析，坏掉一条只丢那一条，不拖垮整份配置
  hotkey.rs       全局快捷键注册 / 分发 / 冲突检测 / 录制时暂停
  window.rs       窗口尺寸的唯一出处（前端用 launcher_metrics 来取）；工具窗口的规格集中在
                  ToolWindow 常量里，开窗带的参数也统一由这里暂存（take_pending），
                  关窗前记住大小和位置，下次原样打开；
                  搜索框常驻预热（只隐藏不销毁）；隐藏后按配置延时发 launcher:reset
                  清空现场（计时放 Rust：窗口隐藏时 WebView 会压制前端计时器）；搜索框是非激活 NSPanel，呼出时不激活应用，
                  所以能盖在全屏应用上而不切换空间；显示时放开空间限制、落定后钉在当前空间，
                  切桌面它不会跟着跑；工具窗口按需创建
  tray.rs         菜单栏图标
  matcher.rs      模糊匹配 + 拼音（全拼 / 首字母）+ 英文缩写，标题权重高于附加关键词
  usage.rs        使用频率与最近使用加权（usage.json）
  icons.rs        wicon:// 协议：按需渲染应用图标并缓存到 ~/Library/Caches
  ocr.rs          OCR：Vision 识别 + 系统分词，网址/电话/金额/日期保持完整
  commands.rs     暴露给前端的 invoke 命令。执行普通命令时先收起搜索框（截图要先消失、
                  粘贴要把焦点还回去），**失败时再把它叫回来**——错误是画在搜索框窗口里的
                  轻提示，窗口藏着就等于没反馈，命令会悄无声息地失败
  actions.rs      执行器：打开网址 / 运行 Shell 命令（插件与剪贴板自定义操作共用）
  modules/        功能模块，一个功能一个目录
    mod.rs        Module 协议与注册表（`all()` 是模块清单的唯一一份，线上和测试共用）；
                  模块要读配置就从 search(cfg) 的参数里拿，不要自己存一份。
                  呼出时那一屏和输入后的结果是**两条通道**：context() 管前者、search() 管后者，
                  需要「看情况出现」的命令两条都要实现
    apps/         应用搜索：扫描 .app、读取中文名、FSEvents 监听自动重建
    bookmarks/    Chrome 书签搜索
      loader.rs   发现、解析、扁平化书签文件（mtime 变了自动重载）
      matcher.rs  空格=AND、/=OR、子序列模糊、拼音全拼与首字母
                  结果条数在设置里可调（默认 40，-1 全部，0 不搜书签）
    clipboard/    剪贴板历史
      mod.rs      监听（轮询 changeCount）、多条组合粘贴、切换数据目录；
                  历史与收藏是两个视图（clipboard / favorites），各自可绑全局快捷键
      store.rs    SQLite：收藏/标签、类型筛选、按条数和天数清理、OCR 结果缓存（可搜索）
                  收藏视图右上角有「批量收藏 / 批量删除」：弹出输入框，一行一条。
                  两边同一套行规则（空行、# 注释、自己重复的都跳过），同一份清单既能加也能删——
                  维护一份服务 appId / 常用 SQL 清单就是这么用的。收藏是倒着插的，
                  这样清单第一行排在最上面；已在历史里的补上收藏和标签；
                  删除按内容完全相同去找，库里没有的只报个数
      commands.rs 前端命令（耗时操作为 async）
      pasteboard.rs 系统剪贴板读写、只探类型的轻量 peek、模拟 ⌘V（需辅助功能权限）
    toolbox/      开发工具箱窗口：Base64 / URL / Unicode / UUID / 时间戳 / RSA 的页签式页面
    codec/        编解码的计算本体（工具箱页面和搜索框前缀共用一套 convert）
      text.rs     Base64 / URL / Unicode / UUID
      time.rs     时间戳与日期互转（公历自己算，时区问系统）
    finder/       访达增强：复制绝对路径、新建文本文件（替代 Flicker）
                  「复制绝对路径」只在**呼出 wtools 时人待在访达里**才出现：还没输入就摆在那一屏
                  （Module::context），输入后也搜得到（Module::search）——两条通道都要接，
                  只接后者的话「选中文件 → 呼出 → 回车」这条最常用的路径上它根本不出现。
                  判断用的是呼出那一刻记下的前台应用（window::front_app_at_show），
                  不是此刻的——面板亮起来之后再问可能问到 wtools 自己。
                  到底选没选中东西要跑 AppleScript，实测 220ms，呼出路径和按键路径都卡不起，
                  留到执行时判断，没选中会明确报「访达里没有选中任何文件或文件夹」。
                  快捷键不受影响——hidden 只是不进静态搜索索引，照样能绑
      service.rs  注册成 macOS 服务，出现在访达右键的「服务」子菜单。
                  NSSendTypes 声明了 public.file-url，所以系统只在选中了文件时才给出这一项
    json/         JSON 工具：命令入口、按需打开窗口（计算都在前端）
    plugin/       用户自定义插件：声明式，一条配置就是一个命令，可绑快捷键
    qr/           二维码：生成（qrcode crate 出 SVG）与识别（系统 Vision 条码检测），都在独立页面里
    rsa/          RSA 解密：粘贴密文自动试解（密文里的 `\/` 转义、折行、引号先洗掉
                  ——多半是从 JSON 响应或日志里抄来的）；可从 `名字 = 私钥` 的配置文件批量
                  导入——值不像私钥的行跳过，已经存过的内容也跳过
      store.rs    私钥存配置目录下的 rsa-keys.json（0600）。不用钥匙串：它的授权
                  按「单个条目 × 应用签名」记，十几把私钥就要点十几次「始终允许」，
                  换个构建还得从头再来
    services/     服务控制台：按 Native Messaging 协议调 LeePlugin 的 host.py，
                  启停本机服务；服务实现仍在那边，两个前端共用一份后端。
                  服务不进搜索框——列表要起 Python 进程，不能放在按键路径上
    unsign/       绕过应用签名：列出应用程序目录、标出带隔离标记的，
                  点一下去隔离标记 + 临时重签（需管理员密码）
    screenshot/   截图：遮罩窗口（首次使用时创建，之后只隐藏）、复制 / 保存 / 识别文字
      capture.rs  CoreGraphics 截取鼠标所在显示器、窗口位置列表（窗口吸附）、屏幕录制权限
    suggest/      内容识别：呼出时读剪贴板、打字时读输入，匹配出能对它做什么
    builtin/      wtools 自身命令
    system/       系统命令
  enhance/        系统增强：常驻后台的系统级功能，配置在 config.json 的 enhance 字段
    mod.rs        配置、按变化启停、设置页命令、原应用冲突检测
    import.rs     从 Stats / Mos / Input Source Pro / AltTab 导入设置（TypeRelay、noTunes 只做冲突提示）
    tap.rs        CGEventTap 封装：每个拦截独立线程 + RunLoop，超时被停用时自动恢复
    ax.rs         辅助功能（AX）接口封装：窗口位置 / 标题 / 最小化、AX 通知
    stats.rs      菜单栏系统监控：mach / sysctl / getifaddrs / SMC / IOPowerSources 采样。
                  **每项都采，不看「显示项目」勾了什么**——勾选管的是菜单栏上占不占一格，
                  右键菜单里的详细读数照常给全（没勾磁盘就在菜单里看到「磁盘：–」说不过去）。
                  磁盘剩余用 AvailableCapacityForImportantUsage（含可清除空间，和访达一致，
                  比 df 报的大）。
                  AppKit 绘制模板图。指标两两叠成一格（上下都是数据，不写死标签），
                  全开 100pt、平时 66pt——改版前是 219pt。电量和风扇叠成一格，两行都是纯数字、
                  右对齐，个位严格对齐（带上 % 或 ⚡ 就对不齐了：菜单栏用的是「数字等宽」字体，
                  只有数字等宽）。充电状态改用画出来的闪电（实心 = 充电中、空心 = 接着电源但
                  没在充、不画 = 用电池），位置一直留着，插拔电源不会让整条菜单栏横着抖；
                  不用 ⚡ 字符是因为它在 macOS 上会落到彩色表情字体——菜单栏里会冒出一个
                  黄色大闪电，基线还对不上。没开风扇（或机器没风扇）时电量独占一格、
                  整行居中、带上百分号，闪电跟着放大一号。四态的完整说法在菜单里。
                  网速进位门槛 999.5，菜单栏上不出现四位数
    scroll.rs     鼠标平滑滚动 + 反向：吞掉滚轮事件，动画线程约 120Hz 补发像素滚动
    input_source.rs  按应用切换输入法（TIS）+ 窗口角落指示器（原生 NSPanel）
    switcher.rs   窗口切换器：按键拦截、窗口列表（可见窗口按前后顺序，最小化 / 隐藏的并行读取）、SkyLight 切换窗口
    switcher_ui.rs  窗口切换器界面（原生 NSPanel，预先创建、不抢焦点、不占网页进程）
    music_block.rs  阻止「音乐」自动打开：监听应用启动通知，是「音乐」就强制退出（替代 noTunes）
src/
  launcher/       搜索框窗口（index.html）：App 负责视图切换和窗口尺寸、SearchView 搜索、
                  win.ts 向 Rust 要尺寸并改窗口大小、DefaultsCard（设置页里配推荐功能）
  clipboard/      剪贴板：ClipboardView（搜索框里的视图，mode=history / favorite
                  两种模式共用一套列表）、ClipRow 单行、ClipSheet 字数统计与命令输出、
                  TagSheet 标签编辑 + ClipboardTab（设置页）
    menu.ts       右键菜单里出现哪些条目、叫什么名字（纯函数，有测试）；
                  按下去干什么由视图按 id 分发
  bookmarks/      书签：BookmarkTab（设置页的文件夹黑名单）
  rsa/            RSA：RsaTab（设置页「解密」标签）——私钥增删、边粘边校验位数、
                  删除二次确认、从文件批量导入
  settings/       设置窗口（settings.html）：导航骨架 + 通用页 + 快捷键页，
                  插件 / 书签 / 剪贴板 / 服务 / 解密各自成组件
  services/       服务控制台窗口（services.html）、设置页「服务」标签，两者共用 ServiceList
  unsign/         绕过签名窗口（unsign.html）：应用列表 + 筛选
  toolbox/        开发工具箱窗口（toolbox.html）：页签 + 输入 + 结果逐条复制，Esc 关窗
  qr/             二维码窗口（qr.html）：生成页边打边预览、识别页可读剪贴板图片或选文件，Esc 关窗
  shot/           截图遮罩（shot.html）：框选、窗口吸附、标注工具（shapes.ts）、
                  Toolbar 工具条、Magnifier 放大镜取色
    geometry.ts   坐标/矩形原语 + 选区八个控制点的位置、命中、拖动结果。
                  零依赖的纯函数，便于单独跑测试（边界算术靠肉眼最容易放过）
  json/           JSON 工具窗口（json.html），Esc 关窗
    core.ts       宽松解析（注释/尾逗号/单引号/转义过的 JSON/Java toString）、大整数不丢精度、
                  Java 对象展开、*Timestamp 转毫秒、扩展字段 Map 序列化、格式化、转义、结构对比
    editor.ts     CodeMirror 配置（只挑需要的扩展）
    FormatTab / DiffTab  格式化页、对比页（对比页按需加载）
  lib/            boot.ts 窗口启动（样式、开发模拟层、挂载）、api.ts invoke 封装、
                  feedback.svelte.ts + Toast.svelte 轻提示（全应用一套反馈）、
                  prefs.ts 窗口本地小状态（localStorage）、icons.ts + Icon.svelte 图标、
                  ContextMenu.svelte 右键菜单、hotkey.ts 快捷键格式化、
                  toolWindow.ts 工具窗口的关窗按键与开窗参数、
                  OcrPanel（剪贴板与截图共用的识别结果面板）
```

## 加功能：先问要不要写代码

能用「打开某网址 / 跑个脚本」表达的，**不用改代码**：设置 → 插件新建一条即可。
插件是声明式的（不是动态库、也不是独立进程），匹配走主程序那张索引，
按键时零额外开销，只有按下回车才执行；可以搜索、可以绑全局快捷键。

需要参与搜索、画界面、或者调系统 API 的（书签、二维码、编解码这类），才新增 Rust 模块：

1. 在 `src-tauri/src/modules/` 新建**目录**（一个功能一个目录），实现 `Module`：
   - `commands()` 返回静态命令：自动进入搜索，也自动出现在设置页、可绑定快捷键；
     带 `prefix` 的命令回车后把前缀填进搜索框、不关窗（`b64 <文本>` 这类需要接着输入内容的）
   - `search()` 返回动态结果（如应用列表）
   - `execute()` 执行命令
   - `dynamic()` 返回运行时才知道的命令（插件就靠它进快捷键列表）
2. 在 `lib.rs` 的 `Registry::new(vec![...])` 中注册。
3. 需要独立界面的功能（如 JSON 工具、开发工具箱）：新增一个 `xxx.html` 入口 + `vite.config.ts` 的 input，
   在 `window.rs` 加一条 `ToolWindow` 常量（并登记进 `TOOL_WINDOWS`），用 `window::open_with`
   开窗并带上参数；前端 `main.ts` 调 `boot()`，组件里用 `closeOnEscape(label)` + `onOpen(label, …)`。
   窗口关闭即销毁，不常驻内存，大小和位置会自动记住。
