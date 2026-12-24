//! 模型调用入口：协议中立的 trait、统一选择入口与各协议适配器。
//!
//! 适配器只负责把中立的 `HistoryEntry` 转成线协议请求、把响应解析回
//! `AssistantTurn`。端点、密钥、模型名和额外请求字段全部由上层传入，
//! 这里不包含任何具体服务商的默认配置。

pub mod chat;
pub mod messages;
pub mod responses;

pub use chat::ChatLlm;
pub use messages::MessagesLlm;
pub use responses::ResponsesLlm;

use crate::message::{AssistantTurn, HistoryEntry};
use reqwest::{blocking::Client, redirect::Policy};
use serde_json::Value;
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

/// 统一入口：上层选定协议并传入全部连接配置，由 `build` 构造适配器。
///
/// `extra_body` 会合并到请求体顶层，用于协议之外的可选字段；
/// 适配器本身不内置任何服务商的默认端点或扩展字段。
pub enum Provider {
    Chat {
        endpoint: String,
        api_key: String,
        model: String,
        extra_body: Option<Value>,
    },
    Responses {
        endpoint: String,
        api_key: String,
        model: String,
        extra_body: Option<Value>,
    },
    Messages {
        endpoint: String,
        api_key: String,
        model: String,
        extra_body: Option<Value>,
    },
}

impl Provider {
    /// 未提供额外请求字段时构造 Chat 适配器。
    pub fn chat(endpoint: &str, api_key: &str, model: &str) -> Self {
        Provider::Chat {
            endpoint: endpoint.into(),
            api_key: api_key.into(),
            model: model.into(),
            extra_body: None,
        }
    }

    pub fn responses(endpoint: &str, api_key: &str, model: &str) -> Self {
        Provider::Responses {
            endpoint: endpoint.into(),
            api_key: api_key.into(),
            model: model.into(),
            extra_body: None,
        }
    }

    pub fn messages(endpoint: &str, api_key: &str, model: &str) -> Self {
        Provider::Messages {
            endpoint: endpoint.into(),
            api_key: api_key.into(),
            model: model.into(),
            extra_body: None,
        }
    }

    pub fn with_extra_body(mut self, extra: Value) -> Self {
        match &mut self {
            Provider::Chat { extra_body, .. }
            | Provider::Responses { extra_body, .. }
            | Provider::Messages { extra_body, .. } => *extra_body = Some(extra),
        }
        self
    }

    pub fn build(self) -> Result<Box<dyn LanguageModel>, String> {
        let timeout = Duration::from_secs(60);
        match self {
            Provider::Chat {
                endpoint,
                api_key,
                model,
                extra_body,
            } => Ok(Box::new(
                ChatLlm::with_endpoint(&endpoint, api_key, model, timeout)?
                    .with_extra_body(extra_body)?,
            )),
            Provider::Responses {
                endpoint,
                api_key,
                model,
                extra_body,
            } => Ok(Box::new(
                ResponsesLlm::with_endpoint(&endpoint, api_key, model, timeout)?
                    .with_extra_body(extra_body)?,
            )),
            Provider::Messages {
                endpoint,
                api_key,
                model,
                extra_body,
            } => Ok(Box::new(
                MessagesLlm::with_endpoint(&endpoint, api_key, model, timeout)?
                    .with_extra_body(extra_body)?,
            )),
        }
    }
}

/// 校验并规范化上层传入的额外请求字段。
pub(crate) fn normalize_extra_body(extra: Option<Value>) -> Result<Option<Value>, String> {
    match extra {
        Some(value) if !value.is_object() => Err("额外请求字段必须是 JSON 对象".into()),
        other => Ok(other),
    }
}

/// 把额外请求字段合并到请求体顶层。
pub(crate) fn merge_extra_body(body: &mut Value, extra: &Option<Value>) -> Result<(), String> {
    let Some(extra) = extra else {
        return Ok(());
    };
    let (Some(target), Some(source)) = (body.as_object_mut(), extra.as_object()) else {
        return Err("额外请求字段必须是 JSON 对象".into());
    };
    for (key, value) in source {
        target.insert(key.clone(), value.clone());
    }
    Ok(())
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
