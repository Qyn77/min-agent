//! 显式执行真实多工具验收：cargo run --example multi_tools

use rust_mini_agent::{agent::Agent, llm::DeepSeekLlm, message::HistoryEntry};

fn run() -> Result<(), String> {
    rust_mini_agent::config::load_env()?;
    let mut agent = Agent::new(DeepSeekLlm::from_env()?, 3);
    let answer = agent.run("请分别计算 12 + 8 和 30 - 7。这两个计算互不依赖，请在同一条回复里同时提出两个工具调用，收到两个结果后汇总回答。".into())?;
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
    let mut seen_add = false;
    let mut seen_subtract = false;
    for (call, result) in calls.iter().zip([first, second]) {
        if call.id != result.call_id {
            return Err("调用与结果 ID 不对应".into());
        }
        match call.name.as_str() {
            "add"
                if (call.args == serde_json::json!({"a":12,"b":8})
                    || call.args == serde_json::json!({"a":8,"b":12}))
                    && result.outcome == Ok(serde_json::json!(20)) =>
            {
                seen_add = true
            }
            "subtract"
                if call.args == serde_json::json!({"a":30,"b":7})
                    && result.outcome == Ok(serde_json::json!(23)) =>
            {
                seen_subtract = true
            }
            _ => return Err("工具、参数或实际执行结果不符合预期".into()),
        }
    }
    if !seen_add || !seen_subtract {
        return Err("未同时执行加法和减法".into());
    }
    println!("通过：同一轮提出两个工具请求，ID 与结果一一对应；请同时核对最终回答为 20 和 23。");
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        eprintln!("多工具验收未通过：{error}");
        std::process::exit(1);
    }
}
