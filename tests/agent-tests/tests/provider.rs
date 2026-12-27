use rust_mini_agent::{
    agent::Agent,
    llm::{LanguageModel, Provider},
    message::{AssistantTurn, HistoryEntry, Message, Role, ToolCall},
    tools,
};

#[test]
fn provider_builds_every_protocol_adapter_and_validates_configuration() {
    let endpoint = "http://127.0.0.1:1/v1/chat/completions";
    // 三种协议都通过统一入口构造，端点、密钥与模型名全部由调用方传入。
    for provider in [
        Provider::chat(endpoint, "test-only-key", "test-model"),
        Provider::responses(
            "http://127.0.0.1:1/v1/responses",
            "test-only-key",
            "test-model",
        ),
        Provider::messages(
            "http://127.0.0.1:1/v1/messages",
            "test-only-key",
            "test-model",
        ),
    ] {
        let mut model = provider.build().unwrap();
        assert_eq!(model.chat(&[]).unwrap_err(), "对话历史不能为空");
        // 动态选择的模型可以直接交给 Agent，无需修改循环代码。
        let mut agent = Agent::new(model, 1);
        assert!(agent.run("你好".into()).is_err());
        assert_eq!(agent.history().len(), 1);
    }

    for error in [
        Provider::chat("http://example.com/chat", "k", "m")
            .build()
            .err(),
        Provider::chat(endpoint, "", "m").build().err(),
        Provider::responses(endpoint, "k", " ").build().err(),
        Provider::messages(endpoint, "k\ninvalid", "m")
            .build()
            .err(),
        Provider::chat(endpoint, "k", "m")
            .with_extra_body(serde_json::json!([1]))
            .build()
            .err(),
    ] {
        assert!(error.is_some());
    }
    assert!(
        Provider::chat(endpoint, "k", "m")
            .with_extra_body(serde_json::json!({"thinking":{"type":"disabled"}}))
            .build()
            .is_ok()
    );
}

#[test]
fn tool_metadata_is_protocol_neutral_and_chat_definitions_match() {
    let meta = tools::metadata();
    assert_eq!(meta.len(), 6);
    for tool in &meta {
        assert!(!tool.name.is_empty());
        assert!(!tool.description.is_empty());
        assert_eq!(tool.parameters["type"], "object");
        assert_eq!(tool.parameters["additionalProperties"], false);
    }
    let definitions = tools::definitions();
    assert_eq!(definitions.as_array().unwrap().len(), meta.len());
    for (wire, tool) in definitions.as_array().unwrap().iter().zip(&meta) {
        assert_eq!(wire["type"], "function");
        assert_eq!(wire["function"]["name"], tool.name);
        assert_eq!(wire["function"]["description"], tool.description);
        assert_eq!(wire["function"]["parameters"], tool.parameters);
    }
}

#[test]
fn assistant_turn_carries_process_text_tool_calls_and_provider_state() {
    let turn = AssistantTurn::tool_calls(vec![ToolCall {
        id: "call_1".into(),
        name: "read_file".into(),
        args: serde_json::json!({"path":"note.txt"}),
    }])
    .with_provider_state(serde_json::json!({"thinking_signature":"sig"}));
    assert_eq!(turn.final_text(), None);

    let entry = HistoryEntry::ModelReply(turn);
    let encoded = serde_json::to_value(&entry).unwrap();
    assert_eq!(
        encoded["ModelReply"]["provider_state"]["thinking_signature"],
        "sig"
    );
    let decoded: HistoryEntry = serde_json::from_value(encoded).unwrap();
    let HistoryEntry::ModelReply(restored) = decoded else {
        panic!("应为模型回复");
    };
    assert_eq!(
        restored.provider_state,
        Some(serde_json::json!({"thinking_signature":"sig"}))
    );
    assert_eq!(restored.tool_calls.len(), 1);
}

#[test]
fn legacy_turn_json_is_compatible_with_assistant_turn() {
    let text: AssistantTurn = serde_json::from_value(serde_json::json!({"Text":"旧回答"})).unwrap();
    assert_eq!(text.final_text(), Some("旧回答"));
    // 版本 1～3 的旧算术参数仍可按 [a, b] 读取为对象。
    let calls: AssistantTurn = serde_json::from_value(serde_json::json!({
        "ToolCalls":[{"id":"c","name":"add","args":[2,3]}]
    }))
    .unwrap();
    assert_eq!(calls.tool_calls.len(), 1);
    assert_eq!(calls.tool_calls[0].args, serde_json::json!({"a":2,"b":3}));
    assert_eq!(calls.final_text(), None);

    let user = HistoryEntry::Message(Message {
        role: Role::User,
        content: "你好".into(),
    });
    assert!(
        rust_mini_agent::session::validate_history(&[user, HistoryEntry::ModelReply(text)]).is_ok()
    );
}
