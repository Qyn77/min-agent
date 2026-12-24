//! OpenAI Responses API 适配器（`/v1/responses`）。
//!
//! 线协议特点：条目化 `input[]` / `output[]`，工具调用是 `function_call` 条目，
//! 结果用 `function_call_output` 条目并通过 `call_id` 关联，无状态模式下需把
//! 上一轮的全部 `output` 原样回传到下一轮 `input`。

use std::{env, time::Duration};

use reqwest::{blocking::Client, header::HeaderValue};
use serde_json::{Value, json};

use crate::{
    message::{AssistantTurn, HistoryEntry, Role, ToolCall},
    prompts::system_prompt,
    tools::{self, ToolMeta},
};

use super::{LanguageModel, http_client, parse_endpoint, validate_key_header};

const DEFAULT_ENDPOINT: &str = "https://api.openai.com/v1/responses";
const PROVIDER_NAME: &str = "Responses";

pub struct ResponsesLlm {
    client: Client,
    endpoint: reqwest::Url,
    api_key: String,
    model: String,
}

impl ResponsesLlm {
    pub fn from_env() -> Result<Self, String> {
        let key = env::var("OPENAI_API_KEY").map_err(|_| "缺少环境变量 OPENAI_API_KEY")?;
        let model = env::var("OPENAI_MODEL").map_err(|_| "缺少环境变量 OPENAI_MODEL")?;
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
        validate_key_header(&api_key, "authorization")?;
        let endpoint = parse_endpoint(endpoint)?;
        Ok(Self {
            client: http_client(timeout)?,
            endpoint,
            api_key,
            model,
        })
    }
}

/// Responses 的工具定义：扁平结构，不带 `function` 包裹层。
fn tool_definitions(meta: &[ToolMeta]) -> Value {
    Value::Array(
        meta.iter()
            .map(|tool| {
                json!({
                    "type": "function",
                    "name": tool.name,
                    "description": tool.description,
                    "parameters": tool.parameters,
                    "strict": true,
                })
            })
            .collect(),
    )
}

fn tool_output(result: &crate::message::ToolResult) -> String {
    match &result.outcome {
        Ok(value) => json!({"result": value}).to_string(),
        Err(error) => json!({"error": error}).to_string(),
    }
}

fn input_items(history: &[HistoryEntry]) -> Vec<Value> {
    let mut items = Vec::new();
    for entry in history {
        match entry {
            HistoryEntry::Message(message) => items.push(json!({
                "role": match message.role { Role::User => "user", Role::Assistant => "assistant" },
                "content": message.content,
            })),
            // 无状态模式需要原样回放上一轮的全部 output 条目（含 reasoning）。
            HistoryEntry::ModelReply(turn) => {
                if let Some(saved) = turn
                    .provider_state
                    .as_ref()
                    .and_then(|state| state.get("output"))
                    .and_then(Value::as_array)
                {
                    items.extend(saved.iter().cloned());
                    continue;
                }
                if let Some(text) = &turn.text {
                    items.push(json!({
                        "type": "message",
                        "role": "assistant",
                        "content": [{"type": "output_text", "text": text}],
                    }));
                }
                for call in &turn.tool_calls {
                    items.push(json!({
                        "type": "function_call",
                        "call_id": call.id,
                        "name": call.name,
                        "arguments": call.args.to_string(),
                    }));
                }
            }
            HistoryEntry::ToolResult(result) => items.push(json!({
                "type": "function_call_output",
                "call_id": result.call_id,
                "output": tool_output(result),
            })),
        }
    }
    items
}

impl ResponsesLlm {
    fn request_body(&self, history: &[HistoryEntry]) -> Value {
        json!({
            "model": self.model,
            "instructions": system_prompt(&self.model),
            "input": input_items(history),
            "tools": tool_definitions(&tools::metadata()),
            "store": false,
            "stream": false,
        })
    }
}

impl LanguageModel for ResponsesLlm {
    fn chat(&mut self, history: &[HistoryEntry]) -> Result<AssistantTurn, String> {
        if history.is_empty() {
            return Err("对话历史不能为空".into());
        }
        let body = self.request_body(history);
        let response = self
            .client
            .post(self.endpoint.clone())
            .header(
                reqwest::header::AUTHORIZATION,
                HeaderValue::from_str(&format!("Bearer {}", self.api_key))
                    .map_err(|_| "API Key 包含无效字符")?,
            )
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
    match response.get("status").and_then(Value::as_str) {
        Some("completed") => {}
        Some("incomplete") => return Err("Responses 响应未完整结束，可能达到输出上限".into()),
        Some("failed") => return Err("Responses 响应失败".into()),
        _ => return Err("Responses 响应状态异常".into()),
    }
    let output = response
        .get("output")
        .and_then(Value::as_array)
        .ok_or("Responses 响应缺少 output 数组")?;
    let mut texts = Vec::new();
    let mut calls = Vec::new();
    for item in output {
        match item.get("type").and_then(Value::as_str) {
            Some("message") => {
                if let Some(parts) = item.get("content").and_then(Value::as_array) {
                    for part in parts {
                        if part.get("type").and_then(Value::as_str) == Some("output_text")
                            && let Some(text) = part.get("text").and_then(Value::as_str)
                            && !text.trim().is_empty()
                        {
                            texts.push(text.to_string());
                        }
                    }
                }
            }
            Some("function_call") => {
                let call_id = item
                    .get("call_id")
                    .and_then(Value::as_str)
                    .ok_or("Responses 工具调用缺少 call_id")?;
                let name = item
                    .get("name")
                    .and_then(Value::as_str)
                    .ok_or("Responses 工具调用缺少 name")?;
                let arguments = item
                    .get("arguments")
                    .and_then(Value::as_str)
                    .ok_or("Responses 工具调用缺 arguments")?;
                let args = tools::parse_arguments(name, arguments)?;
                calls.push(ToolCall {
                    id: call_id.to_string(),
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
    if !calls.is_empty() {
        tools::validate_calls(&calls)?;
        return Ok(AssistantTurn {
            text,
            tool_calls: calls,
            provider_state: Some(json!({"output": output})),
        });
    }
    text.map(AssistantTurn::text)
        .ok_or_else(|| "模型回复缺少非空文本或工具调用".into())
}
