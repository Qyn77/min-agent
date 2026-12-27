//! 工具注册、参数验证与执行；工具参数和成功结果统一使用 JSON。
//!
//! 当前注册的是五个文件工具与一个受控 shell 工具。早期教程里的
//! `add`/`subtract`/`multiply`/`divide`/`current_time` 演示工具已移除，
//! 相关说明保留在对应步骤文档中。

mod files;
mod shell;
use crate::message::{ToolCall, ToolResult};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

pub const DEFAULT_WORKSPACE: &str = "workspace";

pub struct ToolExecutor {
    workspace: PathBuf,
}
impl Default for ToolExecutor {
    fn default() -> Self {
        Self::new(DEFAULT_WORKSPACE)
    }
}
impl ToolExecutor {
    /// 文件工具与 shell 工具仅操作此目录；首次操作时创建目录。
    pub fn new(workspace: impl AsRef<Path>) -> Self {
        Self {
            workspace: workspace.as_ref().to_path_buf(),
        }
    }
    pub fn execute(&self, name: &str, args: &Value) -> Result<Value, String> {
        let tool = TOOLS
            .iter()
            .find(|tool| tool.name == name)
            .ok_or("未知工具")?;
        (tool.run)(self, args)
    }
    pub fn execute_call(&self, call: ToolCall) -> ToolResult {
        ToolResult {
            call_id: call.id,
            outcome: self.execute(&call.name, &call.args),
        }
    }
}

pub fn validate_calls(calls: &[ToolCall]) -> Result<(), String> {
    if calls.is_empty() {
        return Err("工具调用列表不能为空".into());
    }
    let mut ids = HashSet::new();
    for call in calls {
        if call.id.trim().is_empty() || call.name.trim().is_empty() {
            return Err("工具调用的 ID 或名称不能为空".into());
        }
        if !ids.insert(call.id.as_str()) {
            return Err("同一批工具调用的 ID 不能重复".into());
        }
    }
    Ok(())
}

struct ToolSpec {
    name: &'static str,
    description: &'static str,
    parameters: fn() -> Value,
    validate: fn(&Value) -> Result<(), String>,
    run: fn(&ToolExecutor, &Value) -> Result<Value, String>,
}

const TOOLS: &[ToolSpec] = &[
    ToolSpec {
        name: "list_directory",
        description: "列出工作目录内指定目录的直接子项，最多 200 项；根目录传 path 为 .。",
        parameters: path_schema,
        validate: validate::<PathArguments>,
        run: files::list_directory,
    },
    ToolSpec {
        name: "read_file",
        description: "读取工作目录内 UTF-8 文本文件，最多 64 KiB；路径相对于工作目录。",
        parameters: path_schema,
        validate: validate::<PathArguments>,
        run: files::read_file,
    },
    ToolSpec {
        name: "write_file",
        description: "在工作目录内创建新的 UTF-8 文本文件，最多 64 KiB；已有文件不会覆盖，父目录必须存在。",
        parameters: || {
            schema(
                json!({"path":{"type":"string"},"content":{"type":"string"}}),
                &["path", "content"],
            )
        },
        validate: validate::<WriteArguments>,
        run: files::write_file,
    },
    ToolSpec {
        name: "edit_file",
        description: "精确修改工作目录内的 UTF-8 文件：old_text 必须非空且恰好出现一次，再替换为 new_text。先读取文件再修改；最多 64 KiB。",
        parameters: || {
            schema(
                json!({"path":{"type":"string"},"old_text":{"type":"string"},"new_text":{"type":"string"}}),
                &["path", "old_text", "new_text"],
            )
        },
        validate: validate::<EditArguments>,
        run: files::edit_file,
    },
    ToolSpec {
        name: "create_directory",
        description: "在工作目录内创建目录，允许逐级创建子目录。",
        parameters: path_schema,
        validate: validate::<PathArguments>,
        run: files::create_directory,
    },
    ToolSpec {
        name: "shell",
        description: "在工作目录内执行一条 shell 命令（非登录、非交互），返回退出码、标准输出和标准错误。命令默认 30 秒超时，输出各截断到 16 KiB；不跟随符号链接离开工作目录，也不通过 cd 或绝对路径直接访问外部目录。可用 shell 查看时间、列文件、运行脚本或组合命令。",
        parameters: || {
            schema(
                json!({
                    "command":{"type":"string","description":"要执行的 shell 命令，例如 date -u 或 ls -la"},
                    "timeout_seconds":{"type":"integer","description":"可选：超时秒数，1～120，默认 30"}
                }),
                &["command"],
            )
        },
        validate: validate::<ShellArguments>,
        run: shell::shell,
    },
];

fn schema(properties: Value, required: &[&str]) -> Value {
    json!({"type":"object","properties":properties,"required":required,"additionalProperties":false})
}
fn path_schema() -> Value {
    schema(json!({"path":{"type":"string"}}), &["path"])
}
/// 协议中立的工具元数据：只给出名称、说明和 JSON Schema，不含线协议外壳。
#[derive(Debug, Clone)]
pub struct ToolMeta {
    pub name: &'static str,
    pub description: &'static str,
    pub parameters: Value,
}

pub fn metadata() -> Vec<ToolMeta> {
    TOOLS
        .iter()
        .map(|tool| ToolMeta {
            name: tool.name,
            description: tool.description,
            parameters: (tool.parameters)(),
        })
        .collect()
}

/// Chat Completions 形状的工具定义；其他协议请用 `metadata()` 自行包装。
pub fn definitions() -> Value {
    crate::llm::chat::tool_definitions(&metadata())
}

fn decode<T: DeserializeOwned>(args: &Value) -> Result<T, String> {
    serde_json::from_value(args.clone()).map_err(|_| "工具参数字段、类型或数量不正确".into())
}
fn validate<T: DeserializeOwned>(args: &Value) -> Result<(), String> {
    decode::<T>(args).map(|_| ())
}
/// 先解析和校验整批参数，再允许 Agent 执行；未知工具交由执行阶段报告。
pub fn parse_arguments(name: &str, arguments: &str) -> Result<Value, String> {
    let args: Value = serde_json::from_str(arguments).map_err(|_| "工具参数不是有效 JSON")?;
    if !args.is_object() {
        return Err("工具参数必须是 JSON 对象".into());
    }
    if let Some(tool) = TOOLS.iter().find(|tool| tool.name == name) {
        (tool.validate)(&args)?;
    }
    Ok(args)
}

pub fn execute(name: &str, args: &Value) -> Result<Value, String> {
    ToolExecutor::default().execute(name, args)
}
pub fn execute_call(call: ToolCall) -> ToolResult {
    ToolExecutor::default().execute_call(call)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PathArguments {
    path: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WriteArguments {
    path: String,
    content: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EditArguments {
    path: String,
    old_text: String,
    new_text: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ShellArguments {
    command: String,
    #[serde(default)]
    timeout_seconds: Option<u64>,
}
