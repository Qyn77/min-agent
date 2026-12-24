use rust_mini_agent::{
    agent::Agent,
    llm::{LanguageModel, MessagesLlm, Provider, ResponsesLlm},
    message::{AssistantTurn, HistoryEntry, Message, Role, ToolCall},
    tools,
};

#[test]
fn provider_builds_every_protocol_adapter_and_validates_configuration() {
    // 三种协议都能通过统一入口构造，且共享同样的配置校验。
    for build in [
        |endpoint: &str| {
            Provider::Chat {
                endpoint: endpoint.into(),
                api_key: "test-only-key".into(),
                model: "test-model".into(),
            }
            .build()
        },
        |_: &str| {
            Provider::Responses {
                api_key: "test-only-key".into(),
                model: "gpt-5".into(),
            }
            .build()
        },
        |_: &str| {
            Provider::Messages {
                api_key: "test-only-key".into(),
                model: "claude".into(),
            }
            .build()
        },
    ] {
        let mut model = build("http://127.0.0.1:1/chat/completions").unwrap();
        assert_eq!(model.chat(&[]).unwrap_err(), "对话历史不能为空");
        // 动态选择的模型可以直接交给 Agent，无需修改循环代码。
        let mut agent = Agent::new(model, 1);
        assert!(agent.run("你好".into()).is_err());
        assert_eq!(agent.history().len(), 1);
    }

    for error in [
        Provider::Chat {
            endpoint: "http://example.com/chat".into(),
            api_key: "k".into(),
            model: "m".into(),
        }
        .build()
        .err(),
        Provider::Responses {
            api_key: "".into(),
            model: "m".into(),
        }
        .build()
        .err(),
        Provider::Messages {
            api_key: "k".into(),
            model: " ".into(),
        }
        .build()
        .err(),
    ] {
        assert!(error.is_some());
    }

    assert!(
        ResponsesLlm::with_endpoint(
            "key".into(),
            "model".into(),
            "http://example.com/v1/responses",
            std::time::Duration::from_secs(1)
        )
        .is_err()
    );
    assert!(
        MessagesLlm::with_endpoint(
            "key\ninvalid".into(),
            "model".into(),
            "https://api.anthropic.com/v1/messages",
            std::time::Duration::from_secs(1)
        )
        .is_err()
    );
}

#[test]
fn tool_metadata_is_protocol_neutral_and_chat_definitions_match() {
    let meta = tools::metadata();
    assert_eq!(meta.len(), 10);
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
        name: "add".into(),
        args: serde_json::json!({"a":2,"b":3}),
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
