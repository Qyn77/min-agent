//! 最小 Agent 的公共入口，供终端程序和独立测试 crate 使用。

pub mod agent;
pub mod cli;
pub mod config;
pub mod events;
pub mod llm;
pub mod message;
pub mod prompts;
pub mod session;
pub mod tools;
