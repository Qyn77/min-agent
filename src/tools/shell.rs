//! 受控 shell 工具：工作目录内执行非交互命令，带超时、输出上限和基本逃逸检查。

use super::{ShellArguments, ToolExecutor, decode};
use serde_json::{Value, json};
use std::{
    fs,
    io::Read,
    path::Path,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

const DEFAULT_TIMEOUT_SECONDS: u64 = 30;
const MAX_TIMEOUT_SECONDS: u64 = 120;
const MAX_OUTPUT_BYTES: usize = 16 * 1024;

impl ToolExecutor {
    /// 准备可执行的工作目录：不允许符号链接根目录，首次操作时创建。
    pub(super) fn workspace_root(&self) -> Result<std::path::PathBuf, String> {
        if fs::symlink_metadata(&self.workspace).is_ok_and(|meta| meta.file_type().is_symlink()) {
            return Err("工作目录不能是符号链接".into());
        }
        fs::create_dir_all(&self.workspace).map_err(|_| "无法创建工作目录")?;
        self.workspace
            .canonicalize()
            .map_err(|_| "无法读取工作目录".into())
    }
}

/// 拒绝明显试图离开工作目录或提权的命令写法；真正的边界由子进程工作目录、
/// 清理后的环境变量和文件工具自身的路径检查共同保证。
fn validate_command(command: &str) -> Result<(), String> {
    let trimmed = command.trim();
    if trimmed.is_empty() {
        return Err("command 不能为空".into());
    }
    if trimmed.len() > 4096 {
        return Err("command 过长".into());
    }
    let padded = format!(" {} ", trimmed.to_ascii_lowercase());
    for token in ["sudo", "su", "chmod", "chown", "mkfs", "shutdown", "reboot"] {
        if padded.contains(&format!(" {token} ")) {
            return Err("该命令不允许在 shell 工具中执行".into());
        }
    }
    if trimmed
        .split_whitespace()
        .any(|token| token == ".." || token.starts_with("../") || token.contains("/../"))
    {
        return Err("命令不能通过 .. 访问工作目录外的位置".into());
    }
    if trimmed.contains(">/etc/") || trimmed.contains(">>/etc/") {
        return Err("命令不能写入工作目录外的位置".into());
    }
    // 拒绝以绝对路径直接引用工作目录外文件；允许常见命令如 /bin/date 与内置的 /dev/null。
    for token in trimmed.split_whitespace() {
        if token.contains("=/")
            || (token.starts_with('/') && token != "/dev/null" && !token.starts_with("/bin/"))
        {
            return Err("命令不能直接引用工作目录外的绝对路径".into());
        }
    }
    Ok(())
}

fn read_limited<R: Read + Send + 'static>(
    mut reader: R,
) -> thread::JoinHandle<std::io::Result<Vec<u8>>> {
    thread::spawn(move || {
        let mut buffer = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            let read = reader.read(&mut chunk)?;
            if read == 0 {
                break;
            }
            // 只保留前 MAX_OUTPUT_BYTES，但继续读空管道，避免子进程阻塞。
            if buffer.len() < MAX_OUTPUT_BYTES {
                let remaining = MAX_OUTPUT_BYTES - buffer.len();
                buffer.extend_from_slice(&chunk[..read.min(remaining)]);
            }
        }
        Ok(buffer)
    })
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn configured_shell() -> String {
    std::env::var("SHELL")
        .ok()
        .filter(|value| Path::new(value).is_file())
        .unwrap_or_else(|| "/bin/sh".to_string())
}

pub(super) fn shell(executor: &ToolExecutor, args: &Value) -> Result<Value, String> {
    let args: ShellArguments = decode(args)?;
    validate_command(&args.command)?;
    let timeout_seconds = args.timeout_seconds.unwrap_or(DEFAULT_TIMEOUT_SECONDS);
    if !(1..=MAX_TIMEOUT_SECONDS).contains(&timeout_seconds) {
        return Err(format!(
            "timeout_seconds 必须在 1～{MAX_TIMEOUT_SECONDS} 之间"
        ));
    }
    let root = executor.workspace_root()?;
    let started = Instant::now();
    let mut child = Command::new(configured_shell())
        .arg("-c")
        .arg(&args.command)
        .current_dir(&root)
        .env("PWD", &root)
        .env("HOME", &root)
        .env_remove("LLM_API_KEY")
        .env_remove("LLM_EXTRA_BODY")
        .env_remove("DEEPSEEK_API_KEY")
        .env_remove("OPENAI_API_KEY")
        .env_remove("ANTHROPIC_API_KEY")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| "无法启动 shell，请检查系统 shell 是否可用")?;
    let stdout = read_limited(child.stdout.take().ok_or("无法读取标准输出")?);
    let stderr = read_limited(child.stderr.take().ok_or("无法读取标准错误")?);
    let mut timed_out = false;
    let status = loop {
        match child.try_wait().map_err(|_| "等待 shell 退出失败")? {
            Some(status) => break status,
            None if started.elapsed() >= Duration::from_secs(timeout_seconds) => {
                timed_out = true;
                let _ = child.kill();
                break child.wait().map_err(|_| "终止超时 shell 失败")?;
            }
            None => thread::sleep(Duration::from_millis(20)),
        }
    };
    let stdout_bytes = stdout
        .join()
        .ok()
        .and_then(|result| result.ok())
        .unwrap_or_default();
    let stderr_bytes = stderr
        .join()
        .ok()
        .and_then(|result| result.ok())
        .unwrap_or_default();
    Ok(json!({
        "exit_code": status.code(),
        "timed_out": timed_out,
        "stdout": text(&stdout_bytes),
        "stderr": text(&stderr_bytes),
        "duration_ms": started.elapsed().as_millis() as u64,
    }))
}
