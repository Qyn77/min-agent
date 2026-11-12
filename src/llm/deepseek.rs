//! 将项目内的历史和模型回复转换为 DeepSeek Chat Completions 协议。

use std::{env, time::Duration};

use reqwest::{blocking::Client, redirect::Policy};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::message::{HistoryEntry, ModelReply, Role, ToolCall};
use crate::prompts::system_prompt;

use super::LanguageModel;

const ENDPOINT: &str = "https://api.deepseek.com/chat/completions";

pub struct DeepSeekLlm {
    client: Client,
    endpoint: reqwest::Url,
    api_key: String,
    model: String,
}

impl DeepSeekLlm {
    pub fn from_env() -> Result<Self, String> {
        let key = env::var("DEEPSEEK_API_KEY").map_err(|_| "缺少环境变量 DEEPSEEK_API_KEY")?;
        let model = env::var("DEEPSEEK_MODEL").map_err(|_| "缺少环境变量 DEEPSEEK_MODEL")?;
        Self::new(key, model)
    }

    pub fn new(api_key: String, model: String) -> Result<Self, String> {
        Self::with_endpoint(api_key, model, ENDPOINT, Duration::from_secs(60))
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
        reqwest::header::HeaderValue::from_str(&format!("Bearer {api_key}"))
            .map_err(|_| "API Key 包含无效字符")?;
        let endpoint = reqwest::Url::parse(endpoint).map_err(|_| "API 端点不是有效 URL")?;
        let local = matches!(
            endpoint.host_str(),
            Some("127.0.0.1" | "localhost" | "[::1]")
        );
        if endpoint.scheme() != "https" && !(endpoint.scheme() == "http" && local) {
            return Err("API 端点需要 HTTPS，本地测试允许 HTTP".into());
        }
        if timeout.is_zero() {
            return Err("请求超时必须大于 0".into());
        }
        let client = Client::builder()
            .timeout(timeout)
            .connect_timeout(timeout.min(Duration::from_secs(10)))
            .redirect(Policy::none())
            .build()
            .map_err(|_| "HTTP 客户端初始化失败")?;
        Ok(Self {
            client,
            endpoint,
            api_key,
            model,
        })
    }
}

impl LanguageModel for DeepSeekLlm {
    fn chat(&mut self, history: &[HistoryEntry]) -> Result<ModelReply, String> {
        if history.is_empty() {
            return Err("对话历史不能为空".into());
        }
        let body = request_body(&self.model, history);
        let response = self
            .client
            .post(self.endpoint.clone())
            .bearer_auth(&self.api_key)
            .json(&body)
            .send()
            .map_err(|error| {
                if error.is_timeout() {
                    "DeepSeek 请求超时".to_string()
                } else {
                    "DeepSeek 网络请求失败".to_string()
                }
            })?;
        if !response.status().is_success() {
            // 服务端错误正文可能回显输入；这里只报告状态码。
            return Err(format!(
                "DeepSeek HTTP 错误：{}",
                response.status().as_u16()
            ));
        }
        let response: ChatResponse = response.json().map_err(|error| {
            if error.is_timeout() {
                "DeepSeek 请求超时"
            } else {
                "DeepSeek 响应不是有效的协议 JSON"
            }
        })?;
        parse_reply(response)
    }
}

fn request_body(model: &str, history: &[HistoryEntry]) -> Value {
    // 每次请求只添加一次，不写进 Agent 历史，因此 /clear 后也仍然生效。
    let mut messages = vec![json!({"role":"system", "content":system_prompt(model)})];
    messages.extend(history.iter().map(|entry| match entry {
        HistoryEntry::Message(message) => json!({
            "role": match message.role { Role::User => "user", Role::Assistant => "assistant" },
            "content": message.content,
        }),
        HistoryEntry::ModelReply(ModelReply::Text(text)) => {
            json!({"role":"assistant", "content":text})
        }
        HistoryEntry::ModelReply(ModelReply::ToolCall(call)) => json!({
            "role":"assistant", "content":null,
            "tool_calls":[{"id":call.id, "type":"function", "function":{
                "name":call.name,
                "arguments":json!({"a":call.args.first(), "b":call.args.get(1)}).to_string(),
            }}],
        }),
        HistoryEntry::ToolResult(result) => json!({
            "role":"tool", "tool_call_id":result.call_id,
            "content":match &result.outcome {
                Ok(value) => json!({"result":value}).to_string(),
                Err(error) => json!({"error":error}).to_string(),
            },
        }),
    }));
    json!({
        "model":model, "messages":messages, "stream":false,
        "thinking":{"type":"disabled"},
        "tools":[{"type":"function", "function":{
            "name":"add", "description":"计算两个整数的和。需要计算加法时调用此工具。",
            "parameters":{
                "type":"object", "properties":{"a":{"type":"integer"}, "b":{"type":"integer"}},
                "required":["a","b"], "additionalProperties":false,
            },
        }}],
    })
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AddArguments {
    a: i64,
    b: i64,
}

fn parse_reply(response: ChatResponse) -> Result<ModelReply, String> {
    let mut choices = response.choices;
    if choices.len() != 1 {
        return Err("DeepSeek 响应必须包含一个 choice".into());
    }
    let choice = choices.remove(0);
    let message = choice.message;
    if message.role != "assistant" {
        return Err("DeepSeek 响应角色不是 assistant".into());
    }
    let mut tool_calls = message.tool_calls.unwrap_or_default();
    if !tool_calls.is_empty() {
        if choice.finish_reason != "tool_calls" {
            return Err("工具调用响应未正常结束".into());
        }
        if tool_calls.len() != 1 {
            return Err("当前教学版本每条回复仅支持一个工具调用，未执行任何调用".into());
        }
        let call = tool_calls.remove(0);
        if call.id.trim().is_empty()
            || call.function.name.trim().is_empty()
            || call.kind != "function"
        {
            return Err("工具调用的 ID、名称或类型无效".into());
        }
        let args: AddArguments = serde_json::from_str(&call.function.arguments)
            .map_err(|_| "工具参数必须是包含 i64 整数 a、b 的 JSON 对象")?;
        return Ok(ModelReply::ToolCall(ToolCall {
            id: call.id,
            name: call.function.name,
            args: vec![args.a, args.b],
        }));
    }
    if choice.finish_reason != "stop" {
        return Err("模型未正常生成最终回答，可能达到输出上限或响应不完整".into());
    }
    let text = message
        .content
        .filter(|text| !text.trim().is_empty())
        .ok_or("模型回复缺少非空文本或工具调用")?;
    Ok(ModelReply::Text(text))
}
