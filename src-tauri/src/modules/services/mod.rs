//! 服务控制台：管理本机常驻服务的启动 / 停止 / 状态
//!
//! 搬自 LeePlugin 的 Chrome 插件「服务启动控制台」。**服务实现没有搬**——那些是 Python，
//! 各自管着 LiteLLM 代理、SFTP 代理这些真东西，重写一遍只会和原版越走越远。
//! 这里走它原本的 Native Messaging 协议（4 字节小端长度前缀 + JSON）直接调 `host.py`，
//! 于是 Chrome 插件和 wtools 是同一份后端的两个前端，加新服务两边都自动看得到。

use super::{CommandDef, Module};
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use tauri::{AppHandle, Manager};

pub struct Services;

const ID: &str = "svc";

/// 查询类操作的超时：只是读状态，慢不到哪去
const TIMEOUT: std::time::Duration = std::time::Duration::from_secs(25);

/// 启停类操作的超时。
///
/// 必须比 host.py 那边等待服务就绪的时间**长**：litellm 启动最多等 30 秒，
/// 之前还要去换一次网关 key（网络请求，最多 15 秒）。这边原来一刀切 25 秒，
/// 冷启动时就会出现「控制台报超时、服务其实几秒后起来了」——
/// 因为 litellm 是 start_new_session 拉起的，杀掉 host.py 并不会把它带走。
const OP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(90);

/// 这条操作要等多久
fn timeout_for(op: &str) -> std::time::Duration {
    match op {
        "start" | "stop" | "restart" => OP_TIMEOUT,
        _ => TIMEOUT,
    }
}

/// 一个服务在列表里的样子，字段与 host.py 的 op_list 一一对应
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Service {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub desc: String,
    #[serde(default)]
    pub note: String,
    /// 这个服务自带哪几块配置面板（host.py 的 META.panels）：
    /// config = 配置文件、logs = 日志、tokens = 网关 key / SSO 凭证
    #[serde(default)]
    pub panels: Vec<String>,
    #[serde(default)]
    pub running: bool,
    /// host.py 那边 pid 可能是字符串也可能是数字，统一当文本收
    #[serde(default)]
    pub pid: Option<serde_json::Value>,
    #[serde(default)]
    pub meta: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

/// host.py 的位置：配置里指定，没配就按惯例找
pub fn host_path(app: &AppHandle) -> Option<PathBuf> {
    let configured = app.state::<crate::config::ConfigStore>().get().services_host.clone();
    if let Some(p) = configured.filter(|p| !p.trim().is_empty()) {
        let path = PathBuf::from(crate::mac::expand_home(&p));
        return path.is_file().then_some(path);
    }
    default_host_path()
}

/// 默认位置：LeePlugin 里那个 Chrome 插件目录
fn default_host_path() -> Option<PathBuf> {
    let home = std::env::var("HOME").ok()?;
    let path = PathBuf::from(home).join("workspace/LeePlugin/chrome/startup/host.py");
    path.is_file().then_some(path)
}

/// 跑 host.py 用哪个 Python。
///
/// **固定用系统 Python，不走 PATH 查找。** host.py 只用标准库（外加 PyYAML，
/// 系统 Python 自带），而靠 PATH 解析会让 wtools 的行为取决于「它是被谁拉起来的」：
/// 从访达启动拿到的是 launchd 那份精简 PATH（解析到 /usr/bin/python3），
/// 从终端用 `pnpm tauri dev` 启动则继承 shell 的 PATH，可能解析到 python.org 装的那个——
/// 那种 Python 没跑过 `Install Certificates.command` 的话根本没有 CA 证书包，
/// 换网关 key 的 HTTPS 请求会直接报 CERTIFICATE_VERIFY_FAILED，
/// 于是「服务控制台启动失败、终端里跑同一条命令却没事」。
/// 服务里的进程（如 litellm）也是装在系统 Python 下的，这里保持一致。
fn python_bin() -> &'static str {
    const SYSTEM: &str = "/usr/bin/python3";
    if std::path::Path::new(SYSTEM).is_file() {
        SYSTEM
    } else {
        "python3"
    }
}

/// 按 Native Messaging 协议发一条消息、收一条回复
fn call(host: &PathBuf, msg: &serde_json::Value) -> Result<serde_json::Value, String> {
    let body = serde_json::to_vec(msg).map_err(|e| e.to_string())?;
    let timeout = timeout_for(msg.get("op").and_then(|v| v.as_str()).unwrap_or(""));
    let mut child = Command::new(python_bin())
        .arg(host)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("用 {} 启动 host.py 失败: {e}", python_bin()))?;

    // 4 字节小端长度 + JSON
    {
        let mut stdin = child.stdin.take().ok_or("拿不到 host.py 的输入流")?;
        stdin
            .write_all(&(body.len() as u32).to_le_bytes())
            .and_then(|()| stdin.write_all(&body))
            .map_err(|e| format!("写入失败: {e}"))?;
    }

    // 超时保护：服务脚本卡住时不能把界面一起拖死
    let (tx, rx) = std::sync::mpsc::channel();
    let mut stdout = child.stdout.take().ok_or("拿不到 host.py 的输出流")?;
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let r = stdout.read_to_end(&mut buf).map(|_| buf);
        let _ = tx.send(r);
    });
    let out = match rx.recv_timeout(timeout) {
        Ok(Ok(buf)) => buf,
        Ok(Err(e)) => {
            let _ = child.kill();
            return Err(format!("读取失败: {e}"));
        }
        Err(_) => {
            let _ = child.kill();
            return Err(format!(
                "host.py {} 秒没有返回（服务可能仍在后台启动，稍后刷新看看）",
                timeout.as_secs()
            ));
        }
    };
    let _ = child.wait();

    if out.len() < 4 {
        let mut err = String::new();
        if let Some(mut e) = child.stderr.take() {
            let _ = e.read_to_string(&mut err);
        }
        return Err(if err.trim().is_empty() {
            "host.py 没有返回内容".into()
        } else {
            format!("host.py 出错: {}", err.trim())
        });
    }
    let len = u32::from_le_bytes([out[0], out[1], out[2], out[3]]) as usize;
    let json = out.get(4..4 + len).ok_or("host.py 返回的内容不完整")?;
    serde_json::from_slice(json).map_err(|e| format!("解析返回值失败: {e}"))
}

/// 列出所有服务
pub fn list(app: &AppHandle) -> Result<Vec<Service>, String> {
    let host = host_path(app).ok_or("没有找到 host.py，请在设置里指定路径")?;
    let resp = call(&host, &serde_json::json!({ "op": "list" }))?;
    if !resp.get("ok").and_then(|v| v.as_bool()).unwrap_or(false) {
        return Err(message_of(&resp));
    }
    let services: Vec<Service> = serde_json::from_value(
        resp.get("services").cloned().unwrap_or(serde_json::Value::Array(vec![])),
    )
    .map_err(|e| format!("解析服务列表失败: {e}"))?;
    Ok(services)
}

/// 对某个服务执行操作（start / stop / restart…）
pub fn op(app: &AppHandle, service: &str, action: &str) -> Result<String, String> {
    let host = host_path(app).ok_or("没有找到 host.py，请在设置里指定路径")?;
    let resp = call(&host, &serde_json::json!({ "op": action, "svc": service }))?;
    let ok = resp.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
    let msg = message_of(&resp);
    if ok { Ok(msg) } else { Err(msg) }
}

/// 服务自己的扩展操作（配置、日志、token……）：原样把 host.py 的回包交给前端。
///
/// 这些操作各有各的返回字段（`text` 是配置内容或日志，litellm 的 `status` 还带
/// `models`/`key_masked`/`sso_expires`），在 Rust 这边定义一堆结构体只会跟着那边改，
/// 所以这里只负责「送过去、拿回来」，字段由前端按面板解释。
pub fn call_op(
    app: &AppHandle,
    service: &str,
    action: &str,
    text: Option<String>,
) -> Result<serde_json::Value, String> {
    let host = host_path(app).ok_or("没有找到 host.py，请在设置里指定路径")?;
    let mut msg = serde_json::json!({ "op": action, "svc": service });
    if let Some(t) = text {
        msg["text"] = serde_json::Value::String(t);
    }
    let resp = call(&host, &msg)?;
    if resp.get("ok").and_then(|v| v.as_bool()).unwrap_or(false) {
        Ok(resp)
    } else {
        Err(message_of(&resp))
    }
}

fn message_of(resp: &serde_json::Value) -> String {
    resp.get("message")
        .or_else(|| resp.get("text"))
        .and_then(|v| v.as_str())
        .unwrap_or("没有更多信息")
        .to_string()
}

pub fn open(app: &AppHandle) -> Result<(), String> {
    crate::window::open_notify(app, &crate::window::SERVICES)
}

impl Module for Services {
    fn id(&self) -> &'static str {
        ID
    }
    fn name(&self) -> &'static str {
        "服务"
    }

    fn commands(&self) -> Vec<CommandDef> {
        vec![CommandDef {
            key: "open",
            title: "服务控制台",
            subtitle: "启动 / 停止本机服务",
            icon: "🎛️",
            keywords: &["service", "服务", "fuwu", "console", "启动"],
            view: None,
            hidden: false,
        }]
    }

    fn execute(&self, key: &str, app: &AppHandle) -> Result<(), String> {
        match key {
            "open" => open(app),
            _ => Err(format!("未知命令 {key}")),
        }
    }
}

pub mod commands {
    use super::*;
    use tauri::State;

    /// 列表。起 Python 进程是耗时操作，放到阻塞线程池
    #[tauri::command]
    pub async fn services_list(app: AppHandle) -> Result<Vec<Service>, String> {
        tauri::async_runtime::spawn_blocking(move || list(&app)).await.map_err(|e| e.to_string())?
    }

    #[tauri::command]
    pub async fn services_op(app: AppHandle, service: String, action: String) -> Result<String, String> {
        tauri::async_runtime::spawn_blocking(move || op(&app, &service, &action))
            .await
            .map_err(|e| e.to_string())?
    }

    /// 服务自己的操作：读写配置、取日志、刷新 token……回包原样给前端
    #[tauri::command]
    pub async fn services_call(
        app: AppHandle,
        service: String,
        action: String,
        text: Option<String>,
    ) -> Result<serde_json::Value, String> {
        tauri::async_runtime::spawn_blocking(move || call_op(&app, &service, &action, text))
            .await
            .map_err(|e| e.to_string())?
    }

    /// 当前用的 host.py 路径（设置页显示，空表示没找到）
    #[tauri::command]
    pub fn services_host(app: AppHandle) -> String {
        host_path(&app).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()
    }

    /// 指定 host.py 位置；传空串表示恢复成自动查找
    #[tauri::command]
    pub fn services_set_host(path: String, store: State<'_, crate::config::ConfigStore>) -> Result<(), String> {
        let trimmed = path.trim().to_string();
        if !trimmed.is_empty() && !PathBuf::from(crate::mac::expand_home(&trimmed)).is_file() {
            return Err("这个路径上没有文件".into());
        }
        store.update(|c| c.services_host = (!trimmed.is_empty()).then(|| trimmed.clone()))
    }

    /// 选一个 host.py；用户取消返回 None
    #[tauri::command]
    pub async fn services_choose_host() -> Result<Option<String>, String> {
        tauri::async_runtime::spawn_blocking(|| {
            crate::mac::choose_file("选择 host.py", &["public.python-script", "public.plain-text"])
        })
        .await
        .map_err(|e| e.to_string())?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 必须用系统 Python，不能受 PATH 影响——否则「谁拉起的 wtools」会决定
    /// 调 host.py 时用哪个解释器，踩过一次：python.org 那个没有 CA 证书包，
    /// 服务控制台启动服务直接报证书错误
    #[test]
    fn uses_system_python_not_path() {
        #[cfg(target_os = "macos")]
        assert_eq!(python_bin(), "/usr/bin/python3");
    }

    /// 启停要等得比 host.py 自己的等待更久，否则会出现
    /// 「控制台报超时、服务其实在后台起来了」
    #[test]
    fn start_waits_longer_than_the_script_does() {
        assert!(timeout_for("start") > TIMEOUT);
        assert!(timeout_for("restart") >= timeout_for("start"));
        assert!(timeout_for("start").as_secs() >= 45, "host.py 换 key 15s + 等就绪 30s");
        assert_eq!(timeout_for("list"), TIMEOUT);
    }

    #[test]
    fn reads_messages_out_of_responses() {
        let r = serde_json::json!({ "ok": false, "message": "出错了" });
        assert_eq!(message_of(&r), "出错了");
        // 有的操作返回的是 text
        let r = serde_json::json!({ "ok": true, "text": "一段日志" });
        assert_eq!(message_of(&r), "一段日志");
        assert_eq!(message_of(&serde_json::json!({})), "没有更多信息");
    }

    #[test]
    fn service_json_tolerates_missing_and_odd_fields() {
        // pid 在 host.py 那边有时是字符串有时是数字，desc/note 可能没有
        let s: Service = serde_json::from_value(serde_json::json!({
            "id": "x", "name": "某服务", "running": true, "pid": 123
        }))
        .unwrap();
        assert_eq!(s.id, "x");
        assert!(s.desc.is_empty());
        assert_eq!(s.pid.unwrap(), serde_json::json!(123));
    }

    /// 各服务的面板操作在真机上长什么样。**只打印字段名和长度**——
    /// 配置文件里有 master_key、服务器密码这类东西，不能往日志里倒
    #[test]
    #[ignore = "需要本机有 LeePlugin 的 host.py"]
    fn real_host_panel_ops() {
        let Some(host) = default_host_path() else {
            println!("本机没有 host.py，跳过");
            return;
        };
        let list = call(&host, &serde_json::json!({ "op": "list" })).unwrap();
        for svc in list["services"].as_array().unwrap() {
            let id = svc["id"].as_str().unwrap();
            let panels: Vec<&str> = svc["panels"].as_array().unwrap().iter().filter_map(|p| p.as_str()).collect();
            for op in ["status"].iter().chain(panels.iter().map(|p| match *p {
                "config" => &"get_config",
                "logs" => &"logs",
                _ => &"status",
            })) {
                let resp = call(&host, &serde_json::json!({ "op": op, "svc": id })).unwrap();
                let keys: Vec<&String> = resp.as_object().unwrap().keys().collect();
                let text_len = resp.get("text").and_then(|t| t.as_str()).map(str::len);
                println!("{id} / {op} → ok={} 字段={keys:?} text={text_len:?} 字节", resp["ok"]);
            }
        }
    }

    #[test]
    #[ignore = "需要本机有 LeePlugin 的 host.py"]
    fn real_host_lists_services() {
        let Some(host) = default_host_path() else {
            println!("本机没有 host.py，跳过");
            return;
        };
        let resp = call(&host, &serde_json::json!({ "op": "list" })).unwrap();
        println!("{}", serde_json::to_string_pretty(&resp).unwrap());
        assert_eq!(resp["ok"], true);
    }
}
