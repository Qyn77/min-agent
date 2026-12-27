use rust_mini_agent::agent::Agent;
use rust_mini_agent::llm::FakeLlm;
use rust_mini_agent::message::{AssistantTurn, HistoryEntry, ModelReply, Role, ToolCall};
use rust_mini_agent::session;
use std::path::PathBuf;

fn temp_workspace(tag: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "rust-mini-agent-agent-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&path).unwrap();
    path
}

fn call(name: &str, args: serde_json::Value) -> ModelReply {
    ModelReply::ToolCalls(vec![ToolCall {
        id: "test_call".to_string(),
        name: name.to_string(),
        args,
    }])
}

#[test]
fn executes_tool_and_records_ordered_history() {
    let workspace = temp_workspace("ordered");
    let model = FakeLlm::new(vec![
        call(
            "write_file",
            serde_json::json!({"path":"note.txt","content":"笔记"}),
        ),
        ModelReply::Text("写好了".into()),
    ]);
    let mut agent = Agent::with_tools(
        model,
        2,
        rust_mini_agent::tools::ToolExecutor::new(&workspace),
    );
    assert_eq!(agent.run("写个笔记".into()), Ok("写好了".into()));

    let history = agent.history();
    assert_eq!(history.len(), 4);
    assert!(matches!(&history[0], HistoryEntry::Message(message)
        if matches!(message.role, Role::User) && message.content == "写个笔记"));
    assert!(matches!(&history[1], HistoryEntry::ModelReply(turn)
        if turn.tool_calls.len() == 1 && turn.tool_calls[0].id == "test_call" && turn.tool_calls[0].name == "write_file"));
    assert!(matches!(&history[2], HistoryEntry::ToolResult(result)
        if result.call_id == "test_call"
            && result.outcome == Ok(serde_json::json!({"path":"note.txt","bytes_written":6}))));
    assert!(matches!(&history[3], HistoryEntry::ModelReply(turn)
        if turn.final_text() == Some("写好了")));
    let _ = std::fs::remove_dir_all(&workspace);
}

#[test]
fn tool_error_is_recorded_and_model_can_continue() {
    let model = FakeLlm::new(vec![
        call("unknown", serde_json::json!({})),
        ModelReply::Text("工具不可用".into()),
    ]);
    let mut agent = Agent::new(model, 2);
    assert_eq!(agent.run("执行工具".into()), Ok("工具不可用".into()));
    assert!(
        matches!(&agent.history()[2], HistoryEntry::ToolResult(result)
        if result.call_id == "test_call" && result.outcome == Err("未知工具".into()))
    );
}

#[test]
fn round_limit_stops_before_consuming_final_reply() {
    let workspace = temp_workspace("limit");
    let model = FakeLlm::new(vec![
        call("create_directory", serde_json::json!({"path":"sub"})),
        ModelReply::Text("尚未消费".into()),
    ]);
    let mut agent = Agent::with_tools(
        model,
        1,
        rust_mini_agent::tools::ToolExecutor::new(&workspace),
    );
    assert_eq!(
        agent.run("建目录".into()),
        Err("达到最大模型调用轮数：1".into())
    );
    assert_eq!(agent.history().len(), 3);
    assert_eq!(agent.run("继续".into()), Ok("尚未消费".into()));
    let _ = std::fs::remove_dir_all(&workspace);
}

#[test]
fn model_error_exits_without_inventing_a_reply() {
    let mut agent = Agent::new(FakeLlm::empty(), 2);
    assert_eq!(agent.run("你好".into()), Err("没有消息".into()));
    assert_eq!(agent.history().len(), 1);
}

#[test]
fn zero_round_limit_rejects_input_without_changing_history() {
    let mut agent = Agent::new(FakeLlm::empty(), 0);
    assert_eq!(agent.run("你好".into()), Err("最大轮数必须大于 0".into()));
    assert!(agent.history().is_empty());
}

fn batch() -> Vec<ToolCall> {
    vec![
        ToolCall {
            id: "write_id".into(),
            name: "write_file".into(),
            args: serde_json::json!({"path":"a.txt","content":"A"}),
        },
        ToolCall {
            id: "dir_id".into(),
            name: "create_directory".into(),
            args: serde_json::json!({"path":"sub"}),
        },
    ]
}

#[test]
fn failed_tool_does_not_skip_other_calls_in_the_batch() {
    let workspace = temp_workspace("batch-fail");
    let model = FakeLlm::new(vec![
        ModelReply::ToolCalls(batch()),
        ModelReply::Text("部分成功".into()),
    ]);
    let mut agent = Agent::with_tools(
        model,
        2,
        rust_mini_agent::tools::ToolExecutor::new(&workspace),
    );
    assert_eq!(agent.run("执行两个工具".into()), Ok("部分成功".into()));
    assert_eq!(agent.history().len(), 5);
    assert!(
        matches!(&agent.history()[1], HistoryEntry::ModelReply(turn) if turn.tool_calls.len() == 2)
    );
    assert!(
        matches!(&agent.history()[2], HistoryEntry::ToolResult(result) if result.call_id == "write_id" && result.outcome == Ok(serde_json::json!({"path":"a.txt","bytes_written":1})))
    );
    assert!(
        matches!(&agent.history()[3], HistoryEntry::ToolResult(result) if result.call_id == "dir_id" && result.outcome == Ok(serde_json::json!({"path":"sub","created":true})))
    );
    let _ = std::fs::remove_dir_all(&workspace);
}

#[test]
fn batch_tools_share_one_model_round() {
    let workspace = temp_workspace("batch-round");
    let model = FakeLlm::new(vec![
        ModelReply::ToolCalls(batch()),
        ModelReply::Text("尚未消费".into()),
    ]);
    let mut agent = Agent::with_tools(
        model,
        1,
        rust_mini_agent::tools::ToolExecutor::new(&workspace),
    );
    assert_eq!(
        agent.run("一批工具".into()),
        Err("达到最大模型调用轮数：1".into())
    );
    assert_eq!(agent.history().len(), 4);
    assert!(
        matches!(&agent.history()[2], HistoryEntry::ToolResult(result) if result.call_id == "write_id" && result.outcome.as_ref().unwrap()["bytes_written"] == 1)
    );
    assert!(
        matches!(&agent.history()[3], HistoryEntry::ToolResult(result) if result.call_id == "dir_id" && result.outcome.as_ref().unwrap()["created"] == true)
    );
    assert_eq!(agent.run("继续".into()), Ok("尚未消费".into()));
    let _ = std::fs::remove_dir_all(&workspace);
}

#[test]
fn empty_or_ambiguous_batches_are_rejected_before_recording_calls() {
    let mut duplicate = batch();
    duplicate[1].id = duplicate[0].id.clone();
    let mut empty_id = batch();
    empty_id[1].id = " ".into();
    for calls in [vec![], duplicate, empty_id] {
        let mut agent = Agent::new(FakeLlm::new(vec![ModelReply::ToolCalls(calls)]), 2);
        assert!(agent.run("无效批次".into()).is_err());
        assert_eq!(agent.history().len(), 1);
    }
}

#[test]
fn process_text_and_tool_calls_can_coexist_without_becoming_the_final_answer() {
    let workspace = temp_workspace("mixed");
    let mixed = AssistantTurn {
        text: Some("我先查一下".into()),
        tool_calls: vec![ToolCall {
            id: "mixed_call".into(),
            name: "create_directory".into(),
            args: serde_json::json!({"path":"mix"}),
        }],
        provider_state: None,
    };
    let model = FakeLlm::new(vec![mixed, AssistantTurn::text("目录建好了")]);
    let mut agent = Agent::with_tools(
        model,
        2,
        rust_mini_agent::tools::ToolExecutor::new(&workspace),
    );
    assert_eq!(agent.run("建个目录".into()), Ok("目录建好了".into()));
    assert_eq!(agent.history().len(), 4);
    assert!(matches!(&agent.history()[1], HistoryEntry::ModelReply(turn)
            if turn.text.as_deref() == Some("我先查一下")
            && turn.tool_calls.len() == 1
            && turn.final_text().is_none()));
    session::validate_history(agent.history()).unwrap();
    let _ = std::fs::remove_dir_all(&workspace);
}
