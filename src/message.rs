//! 消息、模型回复、工具调用和完整对话历史。
//!
//! 这里仅描述协议中立的数据，不发送 HTTP 请求，也不执行工具。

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

/// 协议中立的一轮模型输出：过程文本与工具调用可以共存。
///
/// `tool_calls` 非空时表示尚未结束，需要执行工具并回传结果；
/// `tool_calls` 为空且 `text` 非空时才是最终回答。
/// `provider_state` 用于原样保存各家推理签名等不透明字段，Agent 不解读。
#[derive(Debug, Clone, Default, Serialize)]
pub struct AssistantTurn {
    pub text: Option<String>,
    #[serde(default)]
    pub tool_calls: Vec<ToolCall>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_state: Option<Value>,
}

impl AssistantTurn {
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            text: Some(text.into()),
            ..Self::default()
        }
    }

    pub fn tool_calls(tool_calls: Vec<ToolCall>) -> Self {
        Self {
            tool_calls,
            ..Self::default()
        }
    }

    pub fn with_provider_state(mut self, state: Value) -> Self {
        self.provider_state = Some(state);
        self
    }

    /// 仅在无工具调用且文本非空时作为最终回答。
    pub fn final_text(&self) -> Option<&str> {
        if !self.tool_calls.is_empty() {
            return None;
        }
        self.text.as_deref().filter(|text| !text.trim().is_empty())
    }
}

impl<'de> Deserialize<'de> for AssistantTurn {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // 兼容版本 1～3 存档中的 {"Text":...} / {"ToolCalls":[...]}。
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum WireTurn {
            Legacy(ModelReply),
            Current {
                text: Option<String>,
                #[serde(default)]
                tool_calls: Vec<ToolCall>,
                #[serde(default)]
                provider_state: Option<Value>,
            },
        }
        match WireTurn::deserialize(deserializer)? {
            WireTurn::Legacy(reply) => Ok(reply.into()),
            WireTurn::Current {
                text,
                tool_calls,
                provider_state,
            } => Ok(Self {
                text,
                tool_calls,
                provider_state,
            }),
        }
    }
}

/// 简化构造与断言用的便利枚举：纯文本或纯工具调用的一轮输出。
#[derive(Debug, Clone, Deserialize)]
pub enum ModelReply {
    Text(String),
    ToolCalls(Vec<ToolCall>),
}

impl From<ModelReply> for AssistantTurn {
    fn from(reply: ModelReply) -> Self {
        match reply {
            ModelReply::Text(text) => Self::text(text),
            ModelReply::ToolCalls(calls) => Self::tool_calls(calls),
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub enum HistoryEntry {
    Message(Message),
    ModelReply(AssistantTurn),
    ToolResult(ToolResult),
}

impl HistoryEntry {
    pub fn model_reply(reply: impl Into<AssistantTurn>) -> Self {
        Self::ModelReply(reply.into())
    }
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
