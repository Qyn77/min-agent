//! 保存对话历史，重复调用模型并执行工具，直到得到文本回答。

use crate::events::AgentEvent;
use crate::llm::LanguageModel;
use crate::message::{HistoryEntry, Message, ModelReply, Role};
use crate::tools::{ToolExecutor, validate_calls};

pub struct Agent<M: LanguageModel> {
    model: M,
    history: Vec<HistoryEntry>,
    max_rounds: usize,
    tools: ToolExecutor,
}

impl<M: LanguageModel> Agent<M> {
    pub fn new(model: M, max_rounds: usize) -> Self {
        Self::with_tools(model, max_rounds, ToolExecutor::default())
    }

    pub fn with_tools(model: M, max_rounds: usize, tools: ToolExecutor) -> Self {
        Self {
            model,
            history: Vec::new(),
            max_rounds,
            tools,
        }
    }

    pub fn history(&self) -> &[HistoryEntry] {
        &self.history
    }

    pub fn restore_history(&mut self, history: Vec<HistoryEntry>) -> Result<(), String> {
        // 校验成功后才替换，失败时保留当前会话。
        crate::session::validate_history(&history)?;
        self.history = history;
        Ok(())
    }

    pub fn run(&mut self, input: String) -> Result<String, String> {
        self.run_with_events(input, |_| {})
    }

    pub fn run_with_events(
        &mut self,
        input: String,
        mut on_event: impl FnMut(AgentEvent<'_>),
    ) -> Result<String, String> {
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
                ModelReply::ToolCalls(calls) => {
                    // 在执行前校验整批，避免空请求或重复 ID 造成结果关联不清。
                    validate_calls(&calls)?;
                    self.history
                        .push(HistoryEntry::ModelReply(ModelReply::ToolCalls(
                            calls.clone(),
                        )));
                    // 一条模型消息保存整个请求列表，随后每个调用对应一条结果。
                    for call in calls {
                        on_event(AgentEvent::ToolStarted(&call));
                        let result = self.tools.execute_call(call);
                        on_event(AgentEvent::ToolFinished(&result));
                        // 某个工具失败也记录结果，继续完成其他调用。
                        self.history.push(HistoryEntry::ToolResult(result));
                    }
                }
            }
        }

        Err(format!("达到最大模型调用轮数：{}", self.max_rounds))
    }
}
