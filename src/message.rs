//! 消息、模型回复、工具调用和完整对话历史。
//!
//! 这里仅描述数据，不发送 HTTP 请求，也不执行工具。

#[derive(Debug)]
pub enum Role {
    User,
    Assistant,
}

#[derive(Debug)]
pub struct Message {
    pub role: Role,
    pub content: String,
}

#[derive(Debug, Clone)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub args: Vec<i64>,
}

#[derive(Debug)]
pub struct ToolResult {
    pub call_id: String,
    pub outcome: Result<i64, String>,
}

#[derive(Debug)]
pub enum ModelReply {
    Text(String),
    ToolCalls(Vec<ToolCall>),
}

#[derive(Debug)]
pub enum HistoryEntry {
    Message(Message),
    ModelReply(ModelReply),
    ToolResult(ToolResult),
}
