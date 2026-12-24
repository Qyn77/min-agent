//! Anthropic Messages API 适配器（`/v1/messages`）。
//!
//! 线协议特点：系统提示是顶层 `system` 字段，`max_tokens` 必填；工具参数是
//! `input_schema`，模型返回 `content[]` 里的 `tool_use` 块（`input` 已是对象）；
//! 工具结果用 `tool_result` 块放进一条 `role: "user"` 消息，并通过
//! `tool_use_id` 关联；多个结果必须合并到同一条 user 消息且排在最前面。

use std::{env, time::Duration};

use reqwest::blocking::Client;
use serde_json::{Value, json};

use crate::{
    message::{AssistantTurn, HistoryEntry, Role, ToolCall},
    prompts::system_prompt,
    tools::{self, ToolMeta},
};

use super::{LanguageModel, http_client, parse_endpoint, validate_key_header};

const DEFAULT_ENDPOINT: &str = "https://api.anthropic.com/v1/messages";
const ANTHROPIC_VERSION: &str = "2023-06-01";
const DEFAULT_MAX_TOKENS: u32 = 4096;
const PROVIDER_NAME: &str = "Messages";

pub struct MessagesLlm {
    client: Client,
    endpoint: reqwest::Url,
    api_key: String,
    model: String,
    max_tokens: u32,
}

impl MessagesLlm {
    pub fn from_env() -> Result<Self, String> {
        let key = env::var("ANTHROPIC_API_KEY").map_err(|_| "缺少环境变量 ANTHROPIC_API_KEY")?;
        let model = env::var("ANTHROPIC_MODEL").map_err(|_| "缺少环境变量 ANTHROPIC_MODEL")?;
        Self::new(key, model)
    }

    pub fn new(api_key: String, model: String) -> Result<Self, String> {
        Self::with_endpoint(api_key, model, DEFAULT_ENDPOINT, Duration::from_secs(60))
    }

    pub fn with_endpoint(
        api_key: String,
        model: String,
        endpoint: &str,
        timeout: Duration,
    ) -> Result<Self, String> {
        if api_key.trim().is_empty() || model.trim().is_empty() {
            return Err("API Key 和模型名不能为空".into());
        }
        validate_key_header(&api_key, "x-api-key")?;
        let endpoint = parse_endpoint(endpoint)?;
        Ok(Self {
            client: http_client(timeout)?,
            endpoint,
            api_key,
            model,
            max_tokens: DEFAULT_MAX_TOKENS,
        })
    }

    pub fn with_max_tokens(mut self, max_tokens: u32) -> Result<Self, String> {
        if max_tokens == 0 {
            return Err("max_tokens 必须大于 0".into());
        }
        self.max_tokens = max_tokens;
        Ok(self)
    }
}

/// Messages 的工具定义：扁平 `name` / `description` / `input_schema`。
fn tool_definitions(meta: &[ToolMeta]) -> Value {
    Value::Array(
        meta.iter()
            .map(|tool| {
                json!({
                    "name": tool.name,
                    "description": tool.description,
                    "input_schema": tool.parameters,
                })
            })
            .collect(),
    )
}

fn tool_result_block(result: &crate::message::ToolResult) -> Value {
    let (content, is_error) = match &result.outcome {
        Ok(value) => (json!({"result": value}).to_string(), false),
        Err(error) => (json!({"error": error}).to_string(), true),
    };
    json!({
        "type": "tool_result",
        "tool_use_id": result.call_id,
        "content": content,
        "is_error": is_error,
    })
}

fn message_blocks(history: &[HistoryEntry]) -> Vec<Value> {
    let mut messages: Vec<Value> = Vec::new();
    let mut index = 0;
    while index < history.len() {
        match &history[index] {
            HistoryEntry::Message(message) => {
                messages.push(json!({
                    "role": match message.role { Role::User => "user", Role::Assistant => "assistant" },
                    "content": [{"type": "text", "text": message.content}],
                }));
                index += 1;
            }
            HistoryEntry::ModelReply(turn) => {
                let content = match turn
                    .provider_state
                    .as_ref()
                    .and_then(|state| state.get("content"))
                    .and_then(Value::as_array)
                {
                    // 原样回放含 thinking / 签名 的完整 assistant content。
                    Some(saved) => saved.clone(),
                    None => {
                        let mut blocks = Vec::new();
                        if let Some(text) = &turn.text {
                            blocks.push(json!({"type": "text", "text": text}));
                        }
                        for call in &turn.tool_calls {
                            blocks.push(json!({
                                "type": "tool_use",
                                "id": call.id,
                                "name": call.name,
                                "input": call.args,
                            }));
                        }
                        blocks
                    }
                };
                messages.push(json!({"role": "assistant", "content": content}));
                index += 1;
            }
            HistoryEntry::ToolResult(_) => {
                // 连续的多个 ToolResult 必须合并到同一条 user 消息，且排在最前面。
                let mut blocks = Vec::new();
                while let Some(HistoryEntry::ToolResult(result)) = history.get(index) {
                    blocks.push(tool_result_block(result));
                    index += 1;
                }
                // 紧随其后的用户文本消息并入同一条 user 消息，放在 tool_result 之后。
                if let Some(HistoryEntry::Message(message)) = history.get(index)
                    && matches!(message.role, Role::User)
                {
                    blocks.push(json!({"type": "text", "text": message.content}));
                    index += 1;
                }
                messages.push(json!({"role": "user", "content": blocks}));
            }
        }
    }
    messages
}

impl MessagesLlm {
    fn request_body(&self, history: &[HistoryEntry]) -> Value {
        json!({
            "model": self.model,
            "max_tokens": self.max_tokens,
            "system": system_prompt(&self.model),
            "tools": tool_definitions(&tools::metadata()),
            "tool_choice": {"type": "auto"},
            "messages": message_blocks(history),
            "stream": false,
        })
    }
}

impl LanguageModel for MessagesLlm {
    fn chat(&mut self, history: &[HistoryEntry]) -> Result<AssistantTurn, String> {
        if history.is_empty() {
            return Err("对话历史不能为空".into());
        }
        let body = self.request_body(history);
        let response = self
            .client
            .post(self.endpoint.clone())
            .header("x-api-key", &self.api_key)
            .header("anthropic-version", ANTHROPIC_VERSION)
            .json(&body)
            .send()
            .map_err(|error| {
                if error.is_timeout() {
                    format!("{PROVIDER_NAME} 请求超时")
                } else {
                    format!("{PROVIDER_NAME} 网络请求失败")
                }
            })?;
        if !response.status().is_success() {
            // 服务端错误正文可能回显输入；这里只报告状态码。
            return Err(format!(
                "{PROVIDER_NAME} HTTP 错误：{}",
                response.status().as_u16()
            ));
        }
        let response: Value = response.json().map_err(|error| {
            if error.is_timeout() {
                format!("{PROVIDER_NAME} 请求超时")
            } else {
                format!("{PROVIDER_NAME} 响应不是有效的协议 JSON")
            }
        })?;
        parse_reply(response)
    }
}

fn parse_reply(response: Value) -> Result<AssistantTurn, String> {
    let stop_reason = response
        .get("stop_reason")
        .and_then(Value::as_str)
        .ok_or("Messages 响应缺少 stop_reason")?;
    let content = response
        .get("content")
        .and_then(Value::as_array)
        .ok_or("Messages 响应缺少 content 数组")?;
    let mut texts = Vec::new();
    let mut calls = Vec::new();
    for block in content {
        match block.get("type").and_then(Value::as_str) {
            Some("text") => {
                if let Some(text) = block.get("text").and_then(Value::as_str)
                    && !text.trim().is_empty()
                {
                    texts.push(text.to_string());
                }
            }
            Some("tool_use") => {
                let id = block
                    .get("id")
                    .and_then(Value::as_str)
                    .ok_or("Messages 工具调用缺少 id")?;
                let name = block
                    .get("name")
                    .and_then(Value::as_str)
                    .ok_or("Messages 工具调用缺少 name")?;
                let input = block.get("input").ok_or("Messages 工具调用缺少 input")?;
                let args = tools::parse_arguments(name, &input.to_string())?;
                calls.push(ToolCall {
                    id: id.to_string(),
                    name: name.to_string(),
                    args,
                });
            }
            _ => {}
        }
    }
    let text = if texts.is_empty() {
        None
    } else {
        Some(texts.join("\n"))
    };
    match stop_reason {
        "tool_use" => {
            if calls.is_empty() {
                return Err("Messages 响应以 tool_use 结束但缺少工具调用".into());
            }
            tools::validate_calls(&calls)?;
            Ok(AssistantTurn {
                text,
                tool_calls: calls,
                provider_state: Some(json!({"content": content})),
            })
        }
        "end_turn" | "stop_sequence" => text
            .map(AssistantTurn::text)
            .ok_or_else(|| "模型回复缺少非空文本".into()),
        "max_tokens" => Err("Messages 响应达到 max_tokens 上限，回答不完整".into()),
        other => Err(format!("Messages 响应未正常结束：{other}")),
    }
}
