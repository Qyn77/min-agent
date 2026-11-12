//! 模型调用入口。学习路线第 2 步、第 5 步。
//!
//! 输入：对话历史，以及后续加入的工具描述。
//! 输出：模型回复（普通文本或工具调用），或调用错误。

pub mod deepseek;
pub use deepseek::DeepSeekLlm;

use crate::message::{HistoryEntry, ModelReply};

pub trait LanguageModel {
    fn chat(&mut self, history: &[HistoryEntry]) -> Result<ModelReply, String>;
}

pub struct FakeLlm {
    responses: Vec<ModelReply>,
}

impl FakeLlm {
    pub fn new(responses: Vec<ModelReply>) -> Self {
        Self { responses }
    }
}

impl LanguageModel for FakeLlm {
    // 假模型只消耗预设回复；真实模型接入时才会读取并发送历史。
    fn chat(&mut self, _history: &[HistoryEntry]) -> Result<ModelReply, String> {
        if self.responses.is_empty() {
            return Err("没有消息".to_string());
        }
        let msg = self.responses.remove(0);
        Ok(msg)
    }
}
