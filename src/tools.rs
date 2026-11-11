//! 本地工具的描述和执行。学习路线第 3 步。
//!
//! TODO: 从 add(a, b) 加法工具开始，定义名称、参数和执行结果。
//! TODO: 根据模型给出的工具名称找到实现，并检查参数。
//! TODO: 未知工具和非法参数返回错误，供 Agent 写回对话。
//!
//! 模型只提出工具调用请求，Rust 程序实际执行工具。

use crate::message::{ToolCall, ToolResult};

pub fn execute(name: &str, args: &[i64]) -> Result<i64, String> {
    if name == "add" {
        if args.len() != 2 {
            return Err("参数数量不正确".to_string());
        }

        // 调用add 函数
        add(args[0], args[1])
    } else {
        return Err("未知工具".to_string());
    }
}

pub fn add(a: i64, b: i64) -> Result<i64, String> {
    a.checked_add(b).ok_or("整数溢出".to_string())
}

pub fn execute_call(call: ToolCall) -> ToolResult {
    let result = execute(&call.name, &call.args);
    return ToolResult {
        call_id: call.id,
        outcome: result,
    };
}
