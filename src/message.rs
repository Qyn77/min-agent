//! 消息、模型回复、工具调用和完整对话历史。
//!
//! 这里仅描述数据，不发送 HTTP 请求，也不执行工具。

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Serialize, Deserialize)]
pub enum Role {
    User,
    Assistant,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Message {
    pub role: Role,
    pub content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    #[serde(deserialize_with = "deserialize_arguments")]
    pub args: Value,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ToolResult {
    pub call_id: String,
    pub outcome: Result<Value, String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub enum ModelReply {
    Text(String),
    ToolCalls(Vec<ToolCall>),
}

#[derive(Debug, Serialize, Deserialize)]
pub enum HistoryEntry {
    Message(Message),
    ModelReply(ModelReply),
    ToolResult(ToolResult),
}

// 兼容版本 1、2 存档中的 [a, b]；新写入统一使用 JSON 对象。
fn deserialize_arguments<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Value, D::Error> {
    let value = Value::deserialize(deserializer)?;
    if let Some(values) = value.as_array() {
        if values.len() == 2 && values.iter().all(|value| value.as_i64().is_some()) {
            return Ok(serde_json::json!({"a":values[0],"b":values[1]}));
        }
        return Err(serde::de::Error::custom(
            "旧版工具参数必须包含两个 i64 整数",
        ));
    }
    if !value.is_object() {
        return Err(serde::de::Error::custom("工具参数必须是 JSON 对象"));
    }
    Ok(value)
}
