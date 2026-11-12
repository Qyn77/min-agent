//! 执行期间的只读通知，不属于对话历史，也不写入会话存档。

use crate::message::{ToolCall, ToolResult};

#[derive(Debug)]
pub enum AgentEvent<'a> {
    ToolStarted(&'a ToolCall),
    ToolFinished(&'a ToolResult),
}
