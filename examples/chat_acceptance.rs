//! 显式运行真实服务验收：cargo run --example chat_acceptance
//! 需要 LLM_PROTOCOL、LLM_ENDPOINT、LLM_API_KEY 和 LLM_MODEL，默认测试不会运行此示例。

use rust_mini_agent::{
    agent::Agent,
    config,
    message::{HistoryEntry, Role},
    tools::ToolExecutor,
};

fn check_tool_call() -> Result<(), String> {
    let workspace = std::env::temp_dir().join(format!(
        "rust-mini-agent-acceptance-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&workspace).map_err(|_| "无法创建验收工作目录")?;
    let mut agent = Agent::with_tools(
        config::ModelConfig::from_env()?.build()?,
        5,
        ToolExecutor::new(&workspace),
    );
    let answer = agent.run(
        "请务必调用一次 create_directory 工具在工作目录创建 acceptance-demo 目录，收到工具结果后再回答。".into(),
    )?;

    // 验证历史中的请求和结果，不能仅凭最终文本判断是否调用过工具。
    let history = agent.history();
    let outcome: Result<(), String> = match history {
        [
            HistoryEntry::Message(user),
            HistoryEntry::ModelReply(calls_turn),
            HistoryEntry::ToolResult(result),
            HistoryEntry::ModelReply(final_turn),
        ] if matches!(user.role, Role::User)
            && calls_turn.tool_calls.len() == 1
            && calls_turn.tool_calls[0].name == "create_directory"
            && calls_turn.tool_calls[0].args == serde_json::json!({"path":"acceptance-demo"})
            && !calls_turn.tool_calls[0].id.trim().is_empty()
            && calls_turn.tool_calls[0].id == result.call_id
            && result.outcome
                == Ok(serde_json::json!({"path":"acceptance-demo","created":true}))
            && final_turn.final_text() == Some(answer.as_str()) =>
        {
            let call = &calls_turn.tool_calls[0];
            println!("通过：模型请求 create_directory，参数为 {:?}", call.args);
            println!("通过：请求与结果 ID 均为 {}", call.id);
            println!("模型最终回答：{answer}");
            Ok(())
        }
        _ => {
            println!("验收未通过，本次历史：{history:#?}");
            Err("历史未形成预期的用户消息 → 目录请求 → 对应结果 → 最终回答链路".into())
        }
    };
    let _ = std::fs::remove_dir_all(&workspace);
    outcome
}

fn check_direct_answer() -> Result<(), String> {
    // 使用新的 Agent，不混入上一项的历史。
    let mut agent = Agent::new(config::ModelConfig::from_env()?.build()?, 2);
    let answer = agent.run("你好，请用一句中文打招呼，不需要计算，也不要调用工具。".into())?;
    match agent.history() {
        [HistoryEntry::Message(_), HistoryEntry::ModelReply(turn)]
            if turn.final_text() == Some(answer.as_str()) =>
        {
            println!("通过：模型直接回答，未调用工具：{answer}");
            Ok(())
        }
        _ => Err("普通问候没有形成预期的直接回答".into()),
    }
}

fn run() -> Result<(), String> {
    config::load_env()?;
    check_tool_call()?;
    check_direct_answer()?;
    println!("真实服务的工具链路与直接回答验收通过。");
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        eprintln!("真实服务验收未完成：{error}");
        std::process::exit(1);
    }
}
