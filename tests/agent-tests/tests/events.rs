use rust_mini_agent::{
    agent::Agent,
    events::AgentEvent,
    llm::FakeLlm,
    message::{HistoryEntry, ModelReply, ToolCall},
    session,
};

fn calls() -> Vec<ToolCall> {
    vec![
        ToolCall {
            id: "a".into(),
            name: "add".into(),
            args: serde_json::json!({"a":12,"b":8}),
        },
        ToolCall {
            id: "b".into(),
            name: "subtract".into(),
            args: serde_json::json!({"a":30,"b":7}),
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
    let mut agent = Agent::new(
        FakeLlm::new(vec![
            ModelReply::ToolCalls(calls()),
            ModelReply::Text("20 和 23".into()),
        ]),
        2,
    );
    let mut events = Vec::new();
    let answer = agent.run_with_events("计算两个结果".into(), |event| {
        record(event, &mut events)
    });
    assert_eq!(answer, Ok("20 和 23".into()));
    assert_eq!(
        events,
        [
            r#"start:a:add:{"a":12,"b":8}"#,
            "finish:a:Ok(20)",
            r#"start:b:subtract:{"a":30,"b":7}"#,
            "finish:b:Ok(23)"
        ]
    );
    assert_eq!(agent.history().len(), 5);
    session::validate_history(agent.history()).unwrap();
    assert!(
        matches!(&agent.history()[2], HistoryEntry::ToolResult(result) if result.call_id == "a" && result.outcome == Ok(serde_json::json!(20)))
    );
    assert!(
        matches!(&agent.history()[3], HistoryEntry::ToolResult(result) if result.call_id == "b" && result.outcome == Ok(serde_json::json!(23)))
    );
}

#[test]
fn failure_event_is_emitted_and_remaining_tools_still_run() {
    let mut batch = calls();
    batch[0].args = serde_json::json!({"a":i64::MAX,"b":1});
    let mut agent = Agent::new(
        FakeLlm::new(vec![
            ModelReply::ToolCalls(batch),
            ModelReply::Text("部分成功".into()),
        ]),
        2,
    );
    let mut events = Vec::new();
    assert_eq!(
        agent.run_with_events("计算".into(), |event| record(event, &mut events)),
        Ok("部分成功".into())
    );
    assert_eq!(events.len(), 4);
    assert_eq!(events[1], "finish:a:Err(\"整数溢出\")");
    assert_eq!(events[2], r#"start:b:subtract:{"a":30,"b":7}"#);
    assert_eq!(events[3], "finish:b:Ok(23)");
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
            .run_with_events("计算".into(), |event| record(event, &mut events))
            .is_err()
    );
    assert!(events.is_empty());
}

#[test]
fn completed_tools_emit_events_even_when_model_round_limit_is_reached() {
    let mut agent = Agent::new(FakeLlm::new(vec![ModelReply::ToolCalls(calls())]), 1);
    let mut events = Vec::new();
    assert_eq!(
        agent.run_with_events("计算".into(), |event| record(event, &mut events)),
        Err("达到最大模型调用轮数：1".into())
    );
    assert_eq!(events.len(), 4);
    assert_eq!(events[3], "finish:b:Ok(23)");
    assert_eq!(agent.history().len(), 4);
}

#[test]
fn observing_events_does_not_change_answers_or_saved_history() {
    let model = || {
        FakeLlm::new(vec![
            ModelReply::ToolCalls(calls()),
            ModelReply::Text("20 和 23".into()),
        ])
    };
    let mut silent = Agent::new(model(), 2);
    let mut observed = Agent::new(model(), 2);
    let mut events = Vec::new();
    assert_eq!(
        silent.run("计算".into()),
        observed.run_with_events("计算".into(), |event| record(event, &mut events))
    );
    assert_eq!(events.len(), 4);
    assert_eq!(
        serde_json::to_value(silent.history()).unwrap(),
        serde_json::to_value(observed.history()).unwrap()
    );
}
