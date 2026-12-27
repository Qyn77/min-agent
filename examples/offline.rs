//! 无需密钥的核心链路演示：消息、模型回复、工具执行与 shell。
//! 运行：cargo run --example offline

use rust_mini_agent::agent::Agent;
use rust_mini_agent::llm::FakeLlm;
use rust_mini_agent::message::{HistoryEntry, Message, ModelReply, Role, ToolCall};
use rust_mini_agent::tools::{ToolExecutor, execute, execute_call};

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

    let workspace =
        std::env::temp_dir().join(format!("rust-mini-agent-offline-{}", std::process::id()));
    // 演示把工具操作放在临时目录，不污染项目 workspace。
    let executor = ToolExecutor::new(&workspace);
    let responses: Vec<ModelReply> = vec![
        ModelReply::ToolCalls(vec![ToolCall {
            id: String::from("call_demo"),
            name: String::from("write_file"),
            args: serde_json::json!({"path":"hello.txt","content":"hello agent\n"}),
        }]),
        ModelReply::ToolCalls(vec![ToolCall {
            id: String::from("call_shell"),
            name: String::from("shell"),
            args: serde_json::json!({"command":"cat hello.txt && date -u"}),
        }]),
        ModelReply::Text(String::from("文件写好了")),
    ];

    let mut agent = Agent::with_tools(FakeLlm::new(responses), 4, executor);
    match agent.run(String::from("写个文件再打印出来")) {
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

    // 参数校验和错误路径：出现任何字段、类型或多余字段错误都不会执行工具。
    for (name, args) in [
        ("read_file", serde_json::json!({})),
        ("read_file", serde_json::json!({"path": 7})),
        ("write_file", serde_json::json!({"path":"a"})),
        ("shell", serde_json::json!({"command": ""})),
    ] {
        match execute(name, &args) {
            Ok(msg) => println!("工具调用结果为：{:?}", msg),
            Err(e) => println!("出错了：{:?}", e),
        }
    }
    match execute("unknown", &serde_json::json!({})) {
        Ok(msg) => println!("工具调用结果为：{:?}", msg),
        Err(e) => println!("出错了：{:?}", e),
    }

    // 每个请求都有独立 ID，成功和失败都应保留对应 ID。
    let calls = vec![
        ToolCall {
            id: String::from("call_1"),
            name: String::from("create_directory"),
            args: serde_json::json!({"path":"demo"}),
        },
        ToolCall {
            id: String::from("call_2"),
            name: String::from("unknown"),
            args: serde_json::json!({}),
        },
        ToolCall {
            id: String::from("call_3"),
            name: String::from("write_file"),
            args: serde_json::json!({"path":"demo/a.txt","content":"x"}),
        },
        ToolCall {
            id: String::from("call_4"),
            name: String::from("shell"),
            args: serde_json::json!({"command":"echo shell-works"}),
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
    let _ = std::fs::remove_dir_all(&workspace);
}
