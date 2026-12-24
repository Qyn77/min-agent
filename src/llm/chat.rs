//! Chat Completions 协议适配器。
//!
//! DeepSeek 及多数兼容厂商共用这一套线协议，差别只在端点、模型名与少量扩展字段。

use std::{env, time::Duration};

use reqwest::blocking::Client;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    message::{AssistantTurn, HistoryEntry, Role, ToolCall},
    prompts::system_prompt,
    tools::{self, ToolMeta},
};

use super::{LanguageModel, http_client, parse_endpoint, validate_key_header};

const DEEPSEEK_ENDPOINT: &str = "https://api.deepseek.com/chat/completions";

pub struct ChatLlm {
    client: Client,
    endpoint: reqwest::Url,
    api_key: String,
    model: String,
    provider_name: &'static str,
    extra: Option<Value>,
}

/// 兼容旧名称：DeepSeek 是 Chat Completions 家族的一个具体配置。
pub type DeepSeekLlm = ChatLlm;

impl ChatLlm {
    pub fn from_env() -> Result<Self, String> {
        let key = env::var("DEEPSEEK_API_KEY").map_err(|_| "缺少环境变量 DEEPSEEK_API_KEY")?;
        let model = env::var("DEEPSEEK_MODEL").map_err(|_| "缺少环境变量 DEEPSEEK_MODEL")?;
        Self::new(key, model)
    }

    /// DeepSeek 默认配置。
    pub fn new(api_key: String, model: String) -> Result<Self, String> {
        Self::with_endpoint(api_key, model, DEEPSEEK_ENDPOINT, Duration::from_secs(60))
    }

    /// 通用 OpenAI 兼容端点：不附带 DeepSeek 特有的扩展字段。
    pub fn openai_compatible(
        endpoint: &str,
        api_key: String,
        model: String,
    ) -> Result<Self, String> {
        let mut llm = Self::with_endpoint(api_key, model, endpoint, Duration::from_secs(60))?;
        llm.provider_name = "Chat Completions";
        llm.extra = None;
        Ok(llm)
    }

    /// 可指定端点与超时，便于独立测试 crate 使用本地 HTTP 服务。
    pub fn with_endpoint(
        api_key: String,
        model: String,
        endpoint: &str,
        timeout: Duration,
    ) -> Result<Self, String> {
        if api_key.trim().is_empty() || model.trim().is_empty() {
            return Err("API Key 和模型名不能为空".into());
        }
        // 提前验证认证头，不将可能包含密钥的底层错误写入日志。
        validate_key_header(&api_key, "authorization")?;
        let endpoint = parse_endpoint(endpoint)?;
        Ok(Self {
            client: http_client(timeout)?,
            endpoint,
            api_key,
            model,
            provider_name: "DeepSeek",
            extra: Some(json!({"thinking":{"type":"disabled"}})),
        })
    }
}

/// 将协议中立的工具元数据包装成 Chat Completions 的 `tools` 数组。
pub fn tool_definitions(meta: &[ToolMeta]) -> Value {
    Value::Array(
        meta.iter()
            .map(|tool| {
                json!({
                    "type": "function",
                    "function": {
                        "name": tool.name,
                        "description": tool.description,
                        "parameters": tool.parameters,
                    }
                })
            })
            .collect(),
    )
}

impl LanguageModel for ChatLlm {
    fn chat(&mut self, history: &[HistoryEntry]) -> Result<AssistantTurn, String> {
        if history.is_empty() {
            return Err("对话历史不能为空".into());
        }
        let body = self.request_body(history);
        let response = self
            .client
            .post(self.endpoint.clone())
            .bearer_auth(&self.api_key)
            .json(&body)
            .send()
            .map_err(|error| {
                if error.is_timeout() {
                    format!("{} 请求超时", self.provider_name)
                } else {
                    format!("{} 网络请求失败", self.provider_name)
                }
            })?;
        if !response.status().is_success() {
            // 服务端错误正文可能回显输入；这里只报告状态码。
            return Err(format!(
                "{} HTTP 错误：{}",
                self.provider_name,
                response.status().as_u16()
            ));
        }
        let response: ChatResponse = response.json().map_err(|error| {
            if error.is_timeout() {
                format!("{} 请求超时", self.provider_name)
            } else {
                format!("{} 响应不是有效的协议 JSON", self.provider_name)
            }
        })?;
        parse_reply(response)
    }
}

impl ChatLlm {
    fn request_body(&self, history: &[HistoryEntry]) -> Value {
        // 每次请求只添加一次，不写进 Agent 历史，因此 /clear 后也仍然生效。
        let mut messages = vec![json!({"role":"system", "content":system_prompt(&self.model)})];
        messages.extend(history.iter().map(|entry| match entry {
            HistoryEntry::Message(message) => json!({
                "role": match message.role { Role::User => "user", Role::Assistant => "assistant" },
                "content": message.content,
            }),
            HistoryEntry::ModelReply(turn) if turn.tool_calls.is_empty() => {
                json!({"role":"assistant", "content":turn.text})
            }
            HistoryEntry::ModelReply(turn) => json!({
                "role":"assistant", "content":turn.text,
                "tool_calls":turn.tool_calls.iter().map(|call| json!({"id":call.id, "type":"function", "function":{
                    "name":call.name,
                    "arguments":call.args.to_string(),
                }})).collect::<Vec<Value>>(),
            }),
            HistoryEntry::ToolResult(result) => json!({
                "role":"tool", "tool_call_id":result.call_id,
                "content":match &result.outcome {
                    Ok(value) => json!({"result":value}).to_string(),
                    Err(error) => json!({"error":error}).to_string(),
                },
            }),
        }));
        let mut body = json!({
            "model":self.model, "messages":messages, "stream":false,
            "tools":tool_definitions(&tools::metadata()),
        });
        if let (Some(map), Some(extra)) = (body.as_object_mut(), &self.extra) {
            for (key, value) in extra.as_object().into_iter().flatten() {
                map.insert(key.clone(), value.clone());
            }
        }
        body
    }
}

#[derive(Deserialize)]
struct ChatResponse {
    choices: Vec<Choice>,
}

#[derive(Deserialize)]
struct Choice {
    finish_reason: String,
    message: AssistantMessage,
}

#[derive(Deserialize)]
struct AssistantMessage {
    role: String,
    content: Option<String>,
    #[serde(default)]
    tool_calls: Option<Vec<WireToolCall>>,
}

#[derive(Deserialize)]
struct WireToolCall {
    id: String,
    #[serde(rename = "type")]
    kind: String,
    function: FunctionCall,
}

#[derive(Deserialize)]
struct FunctionCall {
    name: String,
    arguments: String,
}

fn parse_reply(response: ChatResponse) -> Result<AssistantTurn, String> {
    let mut choices = response.choices;
    if choices.len() != 1 {
        return Err("DeepSeek 响应必须包含一个 choice".into());
    }
    let choice = choices.remove(0);
    let message = choice.message;
    if message.role != "assistant" {
        return Err("DeepSeek 响应角色不是 assistant".into());
    }
    let text = message.content.filter(|text| !text.trim().is_empty());
    let tool_calls = message.tool_calls.unwrap_or_default();
    if !tool_calls.is_empty() {
        if choice.finish_reason != "tool_calls" {
            return Err("工具调用响应未正常结束".into());
        }
        // 完整解析整批后才交给 Agent；任一参数无效时不会执行前面的调用。
        let calls: Vec<ToolCall> = tool_calls
            .into_iter()
            .map(|call| {
                if call.kind != "function" {
                    return Err("工具调用类型无效".into());
                }
                let args = tools::parse_arguments(&call.function.name, &call.function.arguments)?;
                Ok(ToolCall {
                    id: call.id,
                    name: call.function.name,
                    args,
                })
            })
            .collect::<Result<_, String>>()?;
        tools::validate_calls(&calls)?;
        // content 与 tool_calls 共存时保留过程文本，Candidate 不会把它当作最终回答。
        return Ok(AssistantTurn {
            text,
            tool_calls: calls,
            provider_state: None,
        });
    }
    if choice.finish_reason != "stop" {
        return Err("模型未正常生成最终回答，可能达到输出上限或响应不完整".into());
    }
    text.map(AssistantTurn::text)
        .ok_or_else(|| "模型回复缺少非空文本或工具调用".into())
}
