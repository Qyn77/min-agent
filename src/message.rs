//! 对话中的数据结构。学习路线第 1 步。
//!
//! TODO: 定义 Role 和 Message，先支持用户、助手的文本消息。
//! TODO: 接入工具时，再增加 ToolCall、工具结果和调用 ID。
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
