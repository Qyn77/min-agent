//! 模型调用入口：协议中立的 trait、统一选择入口与各协议适配器。
//!
//! 每个协议适配器只负责两件事：把中立的 `HistoryEntry` 转成线协议请求，
//! 再把线协议响应解析成中立的 `AssistantTurn`。Agent 循环不感知任何协议字段。

pub mod chat;
pub mod messages;
pub mod responses;

pub use chat::{ChatLlm, DeepSeekLlm};
pub use messages::MessagesLlm;
pub use responses::ResponsesLlm;

use crate::message::{AssistantTurn, HistoryEntry};
use reqwest::{blocking::Client, redirect::Policy};
use std::time::Duration;

pub trait LanguageModel {
    fn chat(&mut self, history: &[HistoryEntry]) -> Result<AssistantTurn, String>;
}

impl LanguageModel for Box<dyn LanguageModel> {
    fn chat(&mut self, history: &[HistoryEntry]) -> Result<AssistantTurn, String> {
        (**self).chat(history)
    }
}

pub struct FakeLlm {
    responses: Vec<AssistantTurn>,
}

impl FakeLlm {
    pub fn new(responses: impl IntoIterator<Item = impl Into<AssistantTurn>>) -> Self {
        Self {
            responses: responses.into_iter().map(Into::into).collect(),
        }
    }

    pub fn empty() -> Self {
        Self {
            responses: Vec::new(),
        }
    }
}

impl LanguageModel for FakeLlm {
    // 假模型只消耗预设回复；真实模型接入时才会读取并发送历史。
    fn chat(&mut self, _history: &[HistoryEntry]) -> Result<AssistantTurn, String> {
        if self.responses.is_empty() {
            return Err("没有消息".to_string());
        }
        Ok(self.responses.remove(0))
    }
}

/// 统一入口：调用方选择协议，由 `build` 构造对应的适配器。
///
/// 新增协议时只需增加变体和 `llm/<proto>.rs` 模块，Agent 与 CLI 均不用改动。
pub enum Provider {
    Chat {
        endpoint: String,
        api_key: String,
        model: String,
    },
    Responses {
        api_key: String,
        model: String,
    },
    Messages {
        api_key: String,
        model: String,
    },
}

impl Provider {
    pub fn build(self) -> Result<Box<dyn LanguageModel>, String> {
        match self {
            Provider::Chat {
                endpoint,
                api_key,
                model,
            } => Ok(Box::new(ChatLlm::with_endpoint(
                api_key,
                model,
                &endpoint,
                Duration::from_secs(60),
            )?)),
            Provider::Responses { api_key, model } => {
                Ok(Box::new(ResponsesLlm::new(api_key, model)?))
            }
            Provider::Messages { api_key, model } => {
                Ok(Box::new(MessagesLlm::new(api_key, model)?))
            }
        }
    }
}

/// 各适配器共用的 HTTP 客户端：禁重定向、限制连接与总超时。
pub(crate) fn http_client(timeout: Duration) -> Result<Client, String> {
    if timeout.is_zero() {
        return Err("请求超时必须大于 0".into());
    }
    Client::builder()
        .timeout(timeout)
        .connect_timeout(timeout.min(Duration::from_secs(10)))
        .redirect(Policy::none())
        .build()
        .map_err(|_| "HTTP 客户端初始化失败".into())
}

/// 各适配器共用的端点校验：非本地端点必须使用 HTTPS。
pub(crate) fn parse_endpoint(endpoint: &str) -> Result<reqwest::Url, String> {
    let endpoint = reqwest::Url::parse(endpoint).map_err(|_| "API 端点不是有效 URL")?;
    let local = matches!(
        endpoint.host_str(),
        Some("127.0.0.1" | "localhost" | "[::1]")
    );
    if endpoint.scheme() != "https" && !(endpoint.scheme() == "http" && local) {
        return Err("API 端点需要 HTTPS，本地测试允许 HTTP".into());
    }
    Ok(endpoint)
}

/// 提前验证请求头字符，不将可能包含密钥的底层错误写入日志。
pub(crate) fn validate_key_header(api_key: &str, header: &'static str) -> Result<(), String> {
    let value = if header.eq_ignore_ascii_case("authorization") {
        format!("Bearer {api_key}")
    } else {
        api_key.to_string()
    };
    reqwest::header::HeaderValue::from_str(&value).map_err(|_| "API Key 包含无效字符")?;
    Ok(())
}
