//! 显式执行真实多工具验收：cargo run --example multi_tools

use rust_mini_agent::{agent::Agent, config, message::HistoryEntry};

fn run() -> Result<(), String> {
    config::load_env()?;
    let mut agent = Agent::new(config::ModelConfig::from_env()?.build()?, 4);
    let answer = agent.run(
        "请在 workspace 里分别创建 demo-a 和 demo-b 两个目录。这两件事互不依赖，请在同一条回复里同时提出两个 create_directory 工具调用，收到两个结果后汇总回答。".into(),
    )?;
    println!("本次历史：{:#?}", agent.history());
    println!("最终回答：{answer}");

    let [
        HistoryEntry::Message(_),
        HistoryEntry::ModelReply(calls_turn),
        HistoryEntry::ToolResult(first),
        HistoryEntry::ToolResult(second),
        HistoryEntry::ModelReply(final_turn),
    ] = agent.history()
    else {
        return Err("未形成一批两个工具调用和两个结果的预期历史".into());
    };
    let calls = &calls_turn.tool_calls;
    if final_turn.final_text().is_none() {
        return Err("缺少最终回答".into());
    }
    if calls.len() != 2 || calls[0].id == calls[1].id {
        return Err("调用数量或 ID 不符合预期".into());
    }
    let mut seen_a = false;
    let mut seen_b = false;
    for (call, result) in calls.iter().zip([first, second]) {
        if call.id != result.call_id {
            return Err("调用与结果 ID 不对应".into());
        }
        match call.name.as_str() {
            "create_directory"
                if call.args == serde_json::json!({"path":"demo-a"})
                    && result.outcome
                        == Ok(serde_json::json!({"path":"demo-a","created":true})) =>
            {
                seen_a = true
            }
            "create_directory"
                if call.args == serde_json::json!({"path":"demo-b"})
                    && result.outcome
                        == Ok(serde_json::json!({"path":"demo-b","created":true})) =>
            {
                seen_b = true
            }
            _ => return Err("工具、参数或实际执行结果不符合预期".into()),
        }
    }
    if !seen_a || !seen_b {
        return Err("未同时创建 demo-a 和 demo-b".into());
    }
    println!("通过：同一轮提出两个工具请求，ID 与结果一一对应。");
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        eprintln!("多工具验收未通过：{error}");
        std::process::exit(1);
    }
}
