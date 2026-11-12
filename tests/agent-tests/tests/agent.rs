use codex_rust::agent::Agent;
use codex_rust::llm::FakeLlm;
use codex_rust::message::{HistoryEntry, ModelReply, Role, ToolCall};

fn call(name: &str) -> ModelReply {
    ModelReply::ToolCall(ToolCall {
        id: "test_call".to_string(),
        name: name.to_string(),
        args: vec![2, 3],
    })
}

#[test]
fn executes_tool_and_records_ordered_history() {
    let model = FakeLlm::new(vec![call("add"), ModelReply::Text("结果是 5".into())]);
    let mut agent = Agent::new(model, 2);
    assert_eq!(agent.run("计算 2 + 3".into()), Ok("结果是 5".into()));

    let history = agent.history();
    assert_eq!(history.len(), 4);
    assert!(matches!(&history[0], HistoryEntry::Message(message)
        if matches!(message.role, Role::User) && message.content == "计算 2 + 3"));
    assert!(
        matches!(&history[1], HistoryEntry::ModelReply(ModelReply::ToolCall(call))
        if call.id == "test_call" && call.name == "add")
    );
    assert!(matches!(&history[2], HistoryEntry::ToolResult(result)
        if result.call_id == "test_call" && result.outcome == Ok(5)));
    assert!(
        matches!(&history[3], HistoryEntry::ModelReply(ModelReply::Text(text))
        if text == "结果是 5")
    );
}

#[test]
fn tool_error_is_recorded_and_model_can_continue() {
    let model = FakeLlm::new(vec![call("unknown"), ModelReply::Text("工具不可用".into())]);
    let mut agent = Agent::new(model, 2);
    assert_eq!(agent.run("执行工具".into()), Ok("工具不可用".into()));
    assert!(
        matches!(&agent.history()[2], HistoryEntry::ToolResult(result)
        if result.call_id == "test_call" && result.outcome == Err("未知工具".into()))
    );
}

#[test]
fn round_limit_stops_before_consuming_final_reply() {
    let model = FakeLlm::new(vec![call("add"), ModelReply::Text("尚未消费".into())]);
    let mut agent = Agent::new(model, 1);
    assert_eq!(
        agent.run("计算".into()),
        Err("达到最大模型调用轮数：1".into())
    );
    assert_eq!(agent.history().len(), 3);
    assert_eq!(agent.run("继续".into()), Ok("尚未消费".into()));
}

#[test]
fn model_error_exits_without_inventing_a_reply() {
    let mut agent = Agent::new(FakeLlm::new(vec![]), 2);
    assert_eq!(agent.run("你好".into()), Err("没有消息".into()));
    assert_eq!(agent.history().len(), 1);
}

#[test]
fn zero_round_limit_rejects_input_without_changing_history() {
    let mut agent = Agent::new(FakeLlm::new(vec![]), 0);
    assert_eq!(agent.run("你好".into()), Err("最大轮数必须大于 0".into()));
    assert!(agent.history().is_empty());
}
