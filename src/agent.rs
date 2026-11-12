//! 保存对话历史，重复调用模型并执行工具，直到得到文本回答。

use crate::llm::LanguageModel;
use crate::message::{HistoryEntry, Message, ModelReply, Role};
use crate::tools::execute_call;

pub struct Agent<M: LanguageModel> {
    model: M,
    history: Vec<HistoryEntry>,
    max_rounds: usize,
}

impl<M: LanguageModel> Agent<M> {
    pub fn new(model: M, max_rounds: usize) -> Self {
        Self {
            model,
            history: Vec::new(),
            max_rounds,
        }
    }

    pub fn history(&self) -> &[HistoryEntry] {
        &self.history
    }

    pub fn run(&mut self, input: String) -> Result<String, String> {
        if self.max_rounds == 0 {
            return Err("最大轮数必须大于 0".to_string());
        }

        self.history.push(HistoryEntry::Message(Message {
            role: Role::User,
            content: input,
        }));

        // 一轮表示一次模型调用，工具执行不额外占用一轮。
        for _ in 0..self.max_rounds {
            let reply = self.model.chat(&self.history)?;
            match reply {
                ModelReply::Text(text) => {
                    // 一份文本进入历史，另一份交还调用方。
                    self.history
                        .push(HistoryEntry::ModelReply(ModelReply::Text(text.clone())));
                    return Ok(text);
                }
                ModelReply::ToolCall(call) => {
                    // 保存原请求；执行函数取得复制品的所有权。
                    let result = execute_call(call.clone());
                    self.history
                        .push(HistoryEntry::ModelReply(ModelReply::ToolCall(call)));
                    // 工具错误也回传给模型，让下一轮有机会修正请求。
                    self.history.push(HistoryEntry::ToolResult(result));
                }
            }
        }

        Err(format!("达到最大模型调用轮数：{}", self.max_rounds))
    }
}
