//! 模型调用入口。学习路线第 2 步、第 5 步。
//!
//! TODO: 先写 FakeLlm，按预设顺序返回消息，方便离线观察流程。
//! TODO: 核心循环跑通后，接入一个真实模型的 HTTP API。
//!
//! 输入：对话历史，以及后续加入的工具描述。
//! 输出：模型回复（普通文本或工具调用），或调用错误。
//! 第一次实现可以使用具体类型；接第二种模型时再学习 trait。
//!

use crate::message::ModelReply;

pub struct FakeLlm {
    responses: Vec<ModelReply>,
}

impl FakeLlm {
    pub fn new(responses: Vec<ModelReply>) -> Self {
        Self { responses }
    }

    pub fn chat(&mut self) -> Result<ModelReply, String> {
        if self.responses.is_empty() {
            return Err("没有消息".to_string());
        }
        let msg = self.responses.remove(0);
        Ok(msg)
    }
}
