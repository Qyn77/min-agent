use rust_mini_agent::{
    agent::Agent,
    events::AgentEvent,
    llm::FakeLlm,
    message::{HistoryEntry, ModelReply, ToolCall},
    session,
    tools::ToolExecutor,
};
use std::path::PathBuf;

struct Workspace(PathBuf);
impl Workspace {
    fn new(tag: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "rust-mini-agent-events-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn executor(&self) -> ToolExecutor {
        ToolExecutor::new(&self.0)
    }
}
impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn calls() -> Vec<ToolCall> {
    vec![
        ToolCall {
            id: "a".into(),
            name: "write_file".into(),
            args: serde_json::json!({"path":"a.txt","content":"A"}),
        },
        ToolCall {
            id: "b".into(),
            name: "create_directory".into(),
            args: serde_json::json!({"path":"sub"}),
        },
    ]
}

fn record(event: AgentEvent<'_>, output: &mut Vec<String>) {
    output.push(match event {
        AgentEvent::ToolStarted(call) => format!("start:{}:{}:{}", call.id, call.name, call.args),
        AgentEvent::ToolFinished(result) => match &result.outcome {
            Ok(value) => format!("finish:{}:Ok({value})", result.call_id),
            Err(error) => format!("finish:{}:Err({error:?})", result.call_id),
        },
    });
}

#[test]
fn batch_events_are_ordered_and_correspond_to_recorded_results() {
    let workspace = Workspace::new("ordered");
    let mut agent = Agent::with_tools(
        FakeLlm::new(vec![
            ModelReply::ToolCalls(calls()),
            ModelReply::Text("两个都完成".into()),
        ]),
        2,
        workspace.executor(),
    );
    let mut events = Vec::new();
    let answer = agent.run_with_events("做两件事".into(), |event| record(event, &mut events));
    assert_eq!(answer, Ok("两个都完成".into()));
    assert_eq!(events.len(), 4);
    assert!(events[0].starts_with(r#"start:a:write_file:"#));
    assert!(events[0].contains("a.txt"));
    assert_eq!(
        events[1],
        r#"finish:a:Ok({"bytes_written":1,"path":"a.txt"})"#
    );
    assert_eq!(events[2], r#"start:b:create_directory:{"path":"sub"}"#);
    assert_eq!(events[3], r#"finish:b:Ok({"created":true,"path":"sub"})"#);
    assert_eq!(agent.history().len(), 5);
    session::validate_history(agent.history()).unwrap();
    assert!(
        matches!(&agent.history()[2], HistoryEntry::ToolResult(result) if result.call_id == "a" && result.outcome == Ok(serde_json::json!({"path":"a.txt","bytes_written":1})))
    );
    assert!(
        matches!(&agent.history()[3], HistoryEntry::ToolResult(result) if result.call_id == "b" && result.outcome == Ok(serde_json::json!({"path":"sub","created":true})))
    );
}

#[test]
fn failure_event_is_emitted_and_remaining_tools_still_run() {
    let workspace = Workspace::new("failure");
    let mut agent = Agent::with_tools(
        FakeLlm::new(vec![
            ModelReply::ToolCalls(vec![
                ToolCall {
                    id: "a".into(),
                    name: "write_file".into(),
                    args: serde_json::json!({"path":"a.txt","content":"A"}),
                },
                ToolCall {
                    id: "b".into(),
                    name: "write_file".into(),
                    args: serde_json::json!({"path":"a.txt","content":"again"}),
                },
            ]),
            ModelReply::Text("部分成功".into()),
        ]),
        2,
        workspace.executor(),
    );
    let mut events = Vec::new();
    assert_eq!(
        agent.run_with_events("写两次".into(), |event| record(event, &mut events)),
        Ok("部分成功".into())
    );
    assert_eq!(events.len(), 4);
    assert!(events[1].starts_with("finish:a:Ok("));
    assert!(events[2].starts_with(r#"start:b:write_file:"#));
    assert_eq!(
        events[3],
        r#"finish:b:Err("目标已存在，write_file 只创建新文件")"#
    );
    session::validate_history(agent.history()).unwrap();
}

#[test]
fn text_and_model_errors_do_not_invent_tool_events() {
    for replies in [vec![ModelReply::Text("你好".into())], vec![]] {
        let mut agent = Agent::new(FakeLlm::new(replies), 2);
        let mut events = Vec::new();
        let _ = agent.run_with_events("你好".into(), |event| record(event, &mut events));
        assert!(events.is_empty());
    }
}

#[test]
fn invalid_batch_emits_no_start_events() {
    let mut batch = calls();
    batch[1].id = batch[0].id.clone();
    let mut agent = Agent::new(FakeLlm::new(vec![ModelReply::ToolCalls(batch)]), 2);
    let mut events = Vec::new();
    assert!(
        agent
            .run_with_events("做两件事".into(), |event| record(event, &mut events))
            .is_err()
    );
    assert!(events.is_empty());
}

#[test]
fn completed_tools_emit_events_even_when_model_round_limit_is_reached() {
    let workspace = Workspace::new("limit");
    let mut agent = Agent::with_tools(
        FakeLlm::new(vec![ModelReply::ToolCalls(calls())]),
        1,
        workspace.executor(),
    );
    let mut events = Vec::new();
    assert_eq!(
        agent.run_with_events("做两件事".into(), |event| record(event, &mut events)),
        Err("达到最大模型调用轮数：1".into())
    );
    assert_eq!(events.len(), 4);
    assert!(events[3].starts_with("finish:b:Ok("));
    assert_eq!(agent.history().len(), 4);
}

#[test]
fn observing_events_does_not_change_answers_or_saved_history() {
    let model = || {
        FakeLlm::new(vec![
            ModelReply::ToolCalls(vec![ToolCall {
                id: "a".into(),
                name: "create_directory".into(),
                args: serde_json::json!({"path":"observe"}),
            }]),
            ModelReply::Text("完成".into()),
        ])
    };
    let silent_workspace = Workspace::new("observe-silent");
    let observed_workspace = Workspace::new("observe-events");
    let mut silent = Agent::with_tools(model(), 2, silent_workspace.executor());
    let mut observed = Agent::with_tools(model(), 2, observed_workspace.executor());
    let mut events = Vec::new();
    assert_eq!(
        silent.run("建目录".into()),
        observed.run_with_events("建目录".into(), |event| record(event, &mut events))
    );
    assert_eq!(events.len(), 2);
    assert_eq!(
        serde_json::to_value(silent.history()).unwrap(),
        serde_json::to_value(observed.history()).unwrap()
    );
}
