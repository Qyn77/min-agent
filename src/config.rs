//! 程序启动配置：加载可选的 `.env`，并从环境变量读取模型连接信息。
//!
//! 协议适配器不认识任何具体服务商，端点、密钥、模型名和协议选择都在这里由上层配置。

use crate::llm::Provider;
use std::{env, str::FromStr};

/// 支持的协议家族；由环境变量 `LLM_PROTOCOL` 选择。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Protocol {
    Chat,
    Responses,
    Messages,
}

impl FromStr for Protocol {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.trim().to_ascii_lowercase().as_str() {
            "chat" => Ok(Protocol::Chat),
            "responses" => Ok(Protocol::Responses),
            "messages" => Ok(Protocol::Messages),
            other => Err(format!(
                "未知协议：{other}。可选值：chat、responses、messages"
            )),
        }
    }
}

pub fn load_env() -> Result<(), String> {
    match dotenvy::dotenv() {
        Ok(_) => Ok(()),
        Err(dotenvy::Error::Io(error)) if error.kind() == std::io::ErrorKind::NotFound => {
            // 没有 .env 时仍可直接使用操作系统环境变量。
            Ok(())
        }
        // 解析错误可能包含配置原文，不直接显示底层错误。
        Err(_) => Err("无法加载 .env，请检查文件权限和配置格式".into()),
    }
}

fn required(name: &str) -> Result<String, String> {
    env::var(name)
        .ok()
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| format!("缺少环境变量 {name}"))
}

/// 通用的模型配置：协议、端点、密钥、模型名，以及可选的额外请求字段。
#[derive(Debug, Clone)]
pub struct ModelConfig {
    pub protocol: Protocol,
    pub endpoint: String,
    pub api_key: String,
    pub model: String,
    /// 可选：JSON 文本，合并到请求体顶层，用于协议之外的服务商开关。
    pub extra_body: Option<String>,
}

impl ModelConfig {
    /// 从环境变量读取：`LLM_PROTOCOL`、`LLM_ENDPOINT`、`LLM_API_KEY`、`LLM_MODEL`，
    /// 以及可选的 `LLM_EXTRA_BODY`。已有环境变量优先于 `.env`。
    pub fn from_env() -> Result<Self, String> {
        let protocol = Protocol::from_str(&required("LLM_PROTOCOL")?)?;
        let extra_body = env::var("LLM_EXTRA_BODY")
            .ok()
            .filter(|value| !value.trim().is_empty());
        Ok(Self {
            protocol,
            endpoint: required("LLM_ENDPOINT")?,
            api_key: required("LLM_API_KEY")?,
            model: required("LLM_MODEL")?,
            extra_body,
        })
    }

    /// 构造对应协议的适配器；全部连接参数由本配置传入。
    pub fn build(&self) -> Result<Box<dyn crate::llm::LanguageModel>, String> {
        let extra = match &self.extra_body {
            Some(text) => Some(
                serde_json::from_str(text).map_err(|_| "LLM_EXTRA_BODY 不是有效的 JSON 对象")?,
            ),
            None => None,
        };
        let provider = match self.protocol {
            Protocol::Chat => Provider::chat(&self.endpoint, &self.api_key, &self.model),
            Protocol::Responses => Provider::responses(&self.endpoint, &self.api_key, &self.model),
            Protocol::Messages => Provider::messages(&self.endpoint, &self.api_key, &self.model),
        };
        let provider = match extra {
            Some(value) => provider.with_extra_body(value),
            None => provider,
        };
        provider.build()
    }
}
