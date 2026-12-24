use rust_mini_agent::agent::Agent;
use rust_mini_agent::llm::FakeLlm;
use rust_mini_agent::message::{HistoryEntry, Message, ModelReply, Role, ToolCall};
use rust_mini_agent::tools::{execute, execute_call};
fn main() {
    println!("Rust Agent 学习演示：消息、模型回复和工具执行。");
    let history: Vec<Message> = vec![
        Message {
            role: Role::User,
            content: String::from("你好"),
        },
        Message {
            role: Role::Assistant,
            content: String::from("你好，我是助手"),
        },
    ];
    println!("对话内容：{:?}", history);

    let responses: Vec<ModelReply> = vec![
        ModelReply::ToolCalls(vec![ToolCall {
            id: String::from("call_demo"),
            name: String::from("add"),
            args: serde_json::json!({"a":2,"b":3}),
        }]),
        ModelReply::Text(String::from("计算结果是 5")),
    ];

    let mut agent = Agent::new(FakeLlm::new(responses), 3);
    match agent.run(String::from("计算 2 + 3")) {
        Ok(answer) => println!("Agent 最终回答：{}", answer),
        Err(error) => println!("Agent 错误：{}", error),
    }
    println!("完整对话历史：");
    for entry in agent.history() {
        match entry {
            HistoryEntry::Message(message) => {
                println!("{:?}：{}", message.role, message.content)
            }
            HistoryEntry::ModelReply(turn) => {
                if turn.tool_calls.is_empty() {
                    println!("模型回答：{}", turn.text.as_deref().unwrap_or(""));
                } else {
                    if let Some(text) = &turn.text {
                        println!("模型过程说明：{}", text);
                    }
                    for call in &turn.tool_calls {
                        println!(
                            "模型请求工具：ID={}，名称={}，参数={:?}",
                            call.id, call.name, call.args
                        );
                    }
                }
            }
            HistoryEntry::ToolResult(result) => {
                println!("工具结果：ID={}，{:?}", result.call_id, result.outcome)
            }
        }
    }

    match execute("add", &serde_json::json!({"a":0,"b": 1})) {
        Ok(msg) => println!("工具调用结果为：{:?}", msg),
        Err(e) => println!("出错了：{:?}", e),
    }
    match execute("add", &serde_json::json!({"a":2,"b": 3})) {
        Ok(msg) => println!("工具调用结果为：{:?}", msg), // 预期: Ok(5)
        Err(e) => println!("出错了：{:?}", e),
    }

    match execute("add", &serde_json::json!({"a":-2,"b": 3})) {
        Ok(msg) => println!("工具调用结果为：{:?}", msg), // 预期: Ok(1)
        Err(e) => println!("出错了：{:?}", e),
    }

    match execute("unknown", &serde_json::json!({"a":2,"b": 3})) {
        Ok(msg) => println!("工具调用结果为：{:?}", msg), // 预期: 未知工具错误
        Err(e) => println!("出错了：{:?}", e),
    }

    match execute("add", &serde_json::json!([2])) {
        Ok(msg) => println!("工具调用结果为：{:?}", msg), // 预期: 参数数量错误
        Err(e) => println!("出错了：{:?}", e),
    }

    match execute("add", &serde_json::json!([])) {
        Ok(msg) => println!("工具调用结果为：{:?}", msg), // 预期: 参数数量错误，无越界 panic
        Err(e) => println!("出错了：{:?}", e),
    }

    match execute("add", &serde_json::json!([2, 3, 4])) {
        Ok(msg) => println!("工具调用结果为：{:?}", msg), // 预期: 参数数量错误
        Err(e) => println!("出错了：{:?}", e),
    }

    match execute("add", &serde_json::json!({"a":i64::MAX,"b": 1})) {
        Ok(msg) => println!("工具调用结果为：{:?}", msg), // 预期: 溢出错误，无 panic
        Err(e) => println!("出错了：{:?}", e),
    }

    // 每个请求都有独立 ID，成功和失败都应保留对应 ID。
    let calls = vec![
        ToolCall {
            id: String::from("call_1"),
            name: String::from("add"),
            args: serde_json::json!({"a":2,"b":3}),
        },
        ToolCall {
            id: String::from("call_2"),
            name: String::from("unknown"),
            args: serde_json::json!({"a":2,"b":3}),
        },
        ToolCall {
            id: String::from("call_3"),
            name: String::from("add"),
            args: serde_json::json!({"a":2}),
        },
        ToolCall {
            id: String::from("call_4"),
            name: String::from("add"),
            args: serde_json::json!({"a":i64::MAX,"b":1}),
        },
    ];

    for call in calls {
        // call 的所有权交给 execute_call，后面读取返回的结果。
        let result = execute_call(call);
        match result.outcome {
            Ok(value) => println!("调用 {} 成功：{}", result.call_id, value),
            Err(error) => println!("调用 {} 失败：{}", result.call_id, error),
        }
    }
}
