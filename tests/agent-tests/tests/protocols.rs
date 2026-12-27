//! 用本地模拟 HTTP 服务验证 Responses 与 Messages 两个适配器的线协议。

use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    thread,
    time::Duration,
};

use rust_mini_agent::{
    agent::Agent,
    llm::{LanguageModel, MessagesLlm, ResponsesLlm},
    message::{HistoryEntry, Message, Role},
};
use serde_json::{Value, json};

struct Recorded {
    path: String,
    headers: Vec<(String, String)>,
    body: Value,
}

impl Recorded {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

fn server(replies: Vec<(u16, String)>) -> (String, thread::JoinHandle<Vec<Recorded>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    listener.set_nonblocking(true).unwrap();
    let handle = thread::spawn(move || {
        let mut recorded = Vec::new();
        for (status, body) in replies {
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            let mut stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        assert!(std::time::Instant::now() < deadline, "未收到本地测试请求");
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(error) => panic!("本地服务失败：{error}"),
                }
            };
            stream.set_nonblocking(false).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let mut reader = BufReader::new(&mut stream);
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let path = line.split_whitespace().nth(1).unwrap().to_string();
            let mut headers = Vec::new();
            let mut length = 0;
            loop {
                line.clear();
                assert!(reader.read_line(&mut line).unwrap() > 0);
                if line == "\r\n" {
                    break;
                }
                let (name, value) = line.split_once(':').unwrap();
                if name.eq_ignore_ascii_case("content-length") {
                    length = value.trim().parse().unwrap();
                }
                headers.push((name.trim().to_string(), value.trim().to_string()));
            }
            let mut bytes = vec![0; length];
            reader.read_exact(&mut bytes).unwrap();
            recorded.push(Recorded {
                path,
                headers,
                body: serde_json::from_slice(&bytes).unwrap(),
            });
            drop(reader);
            let _ = write!(
                stream,
                "HTTP/1.1 {status} Test\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
        recorded
    });
    (base, handle)
}

fn history() -> Vec<HistoryEntry> {
    vec![HistoryEntry::Message(Message {
        role: Role::User,
        content: "创建 demo 目录".into(),
    })]
}

fn workspace(tag: &str) -> std::path::PathBuf {
    let path = std::env::temp_dir().join(format!(
        "rust-mini-agent-protocols-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&path).unwrap();
    path
}

fn responses_call() -> String {
    json!({
        "id": "resp_1", "status": "completed",
        "output": [
            {"id":"rs_1","type":"reasoning","summary":[{"type":"summary_text","text":"需要创建目录"}]},
            {"id":"msg_1","type":"message","status":"completed","role":"assistant",
             "content":[{"type":"output_text","text":"我先建一下目录"}]},
            {"id":"fc_1","call_id":"call_resp","type":"function_call",
             "name":"create_directory","arguments":"{\"path\":\"demo\"}"}
        ]
    })
    .to_string()
}

fn responses_text(text: &str) -> String {
    json!({
        "id": "resp_2", "status": "completed",
        "output": [{"id":"msg_2","type":"message","status":"completed","role":"assistant",
            "content":[{"type":"output_text","text":text}]}]
    })
    .to_string()
}

#[test]
fn responses_adapter_round_trips_calls_results_and_replays_output_items() {
    let (base, handle) = server(vec![
        (200, responses_call()),
        (200, responses_text("结果是 5")),
    ]);
    let model = ResponsesLlm::with_endpoint(
        &format!("{base}/v1/responses"),
        "test-only-key".into(),
        "test-model".into(),
        Duration::from_secs(2),
    )
    .unwrap();
    let dir = workspace("responses");
    let mut agent = Agent::with_tools(model, 3, rust_mini_agent::tools::ToolExecutor::new(&dir));
    assert_eq!(agent.run("创建 demo 目录".into()), Ok("结果是 5".into()));
    let requests = handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);

    assert_eq!(requests[0].path, "/v1/responses");
    assert_eq!(
        requests[0].header("authorization"),
        Some("Bearer test-only-key")
    );
    assert_eq!(requests[0].body["model"], "test-model");
    assert!(
        requests[0].body["instructions"]
            .as_str()
            .unwrap()
            .contains("test-model")
    );
    assert_eq!(requests[0].body["store"], false);
    assert_eq!(requests[0].body["input"][0]["role"], "user");
    assert_eq!(requests[0].body["input"][0]["content"], "创建 demo 目录");
    assert_eq!(requests[0].body["tools"][0]["type"], "function");
    assert_eq!(requests[0].body["tools"][0]["name"], "list_directory");
    assert!(requests[0].body["tools"][0].get("function").is_none());
    assert_eq!(requests[0].body["tools"][0]["strict"], true);

    // 二次请求：原样回放上一轮 output（含 reasoning），再追加 function_call_output。
    let input = requests[1].body["input"].as_array().unwrap();
    assert_eq!(input.len(), 5);
    assert_eq!(input[1]["type"], "reasoning");
    assert_eq!(input[2]["type"], "message");
    assert_eq!(input[2]["content"][0]["text"], "我先建一下目录");
    assert_eq!(input[3]["type"], "function_call");
    assert_eq!(input[3]["call_id"], "call_resp");
    assert_eq!(input[4]["type"], "function_call_output");
    assert_eq!(input[4]["call_id"], "call_resp");
    assert_eq!(
        serde_json::from_str::<Value>(input[4]["output"].as_str().unwrap()).unwrap(),
        json!({"result":{"path":"demo","created":true}})
    );

    // 历史中保留过程文本，再次发给下一步时不会丢失。
    let HistoryEntry::ModelReply(turn) = &agent.history()[1] else {
        panic!("应为模型回复");
    };
    assert_eq!(turn.text.as_deref(), Some("我先建一下目录"));
    assert!(turn.provider_state.is_some());
}

#[test]
fn responses_adapter_stores_function_call_output_error_and_rejects_bad_status() {
    let (base, handle) = server(vec![
        (
            200,
            json!({
                "id":"resp_3","status":"completed",
                "output":[{"id":"fc_2","call_id":"call_err","type":"function_call",
                    "name":"read_file","arguments":"{\"path\":\"missing.txt\"}"}]
            })
            .to_string(),
        ),
        (200, responses_text("文件不存在")),
    ]);
    let model = ResponsesLlm::with_endpoint(
        &format!("{base}/v1/responses"),
        "test-only-key".into(),
        "test-model".into(),
        Duration::from_secs(2),
    )
    .unwrap();
    let dir = workspace("responses-error");
    let mut agent = Agent::with_tools(model, 2, rust_mini_agent::tools::ToolExecutor::new(&dir));
    assert_eq!(agent.run("读文件".into()), Ok("文件不存在".into()));
    let requests = handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let output = &requests[1].body["input"][2];
    assert_eq!(output["type"], "function_call_output");
    assert_eq!(
        serde_json::from_str::<Value>(output["output"].as_str().unwrap()).unwrap(),
        json!({"error":"文件不存在或无法读取"})
    );

    for (status, body) in [
        (200, json!({"id":"r","status":"incomplete","output":[]})),
        (200, json!({"id":"r","status":"failed","output":[]})),
        (200, json!({"id":"r","status":"completed","output":[]})),
        (200, json!({"id":"r","status":"completed"})),
        (429, json!({"error":"too many"})),
    ] {
        let (base, handle) = server(vec![(status, body.to_string())]);
        let mut model = ResponsesLlm::with_endpoint(
            &format!("{base}/v1/responses"),
            "test-only-key".into(),
            "test-model".into(),
            Duration::from_secs(2),
        )
        .unwrap();
        assert!(model.chat(&history()).is_err(), "status {status} 应报错");
        handle.join().unwrap();
    }
}

fn messages_call() -> String {
    json!({
        "id": "msg_1", "type": "message", "role": "assistant",
        "stop_reason": "tool_use",
        "content": [
            {"type":"thinking","thinking":"内部推理","signature":"sig_1"},
            {"type":"text","text":"我先建一下目录"},
            {"type":"tool_use","id":"toolu_1","name":"create_directory","input":{"path":"demo"}}
        ]
    })
    .to_string()
}

fn messages_text(text: &str) -> String {
    json!({
        "id": "msg_2", "type": "message", "role": "assistant",
        "stop_reason": "end_turn",
        "content": [{"type":"text","text":text}]
    })
    .to_string()
}

#[test]
fn messages_adapter_round_trips_tool_use_and_merges_results_into_user_message() {
    let (base, handle) = server(vec![
        (200, messages_call()),
        (200, messages_text("结果是 5")),
    ]);
    let model = MessagesLlm::with_endpoint(
        &format!("{base}/v1/messages"),
        "test-only-key".into(),
        "test-model".into(),
        Duration::from_secs(2),
    )
    .unwrap();
    let dir = workspace("messages");
    let mut agent = Agent::with_tools(model, 3, rust_mini_agent::tools::ToolExecutor::new(&dir));
    assert_eq!(agent.run("创建 demo 目录".into()), Ok("结果是 5".into()));
    let requests = handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);

    assert_eq!(requests[0].path, "/v1/messages");
    assert_eq!(requests[0].header("x-api-key"), Some("test-only-key"));
    assert_eq!(requests[0].header("anthropic-version"), Some("2023-06-01"));
    assert_eq!(requests[0].body["model"], "test-model");
    assert_eq!(requests[0].body["max_tokens"], 4096);
    assert!(
        requests[0].body["system"]
            .as_str()
            .unwrap()
            .contains("test-model")
    );
    assert_eq!(requests[0].body["tools"][0]["name"], "list_directory");
    assert!(requests[0].body["tools"][0]["input_schema"].is_object());
    assert!(requests[0].body["tools"][0].get("function").is_none());
    assert_eq!(requests[0].body["tool_choice"]["type"], "auto");
    assert_eq!(requests[0].body["messages"][0]["role"], "user");
    assert_eq!(
        requests[0].body["messages"][0]["content"][0]["text"],
        "创建 demo 目录"
    );

    // 二次请求：assistant 原样回放含 thinking 的 content，tool_result 放进 user 消息。
    let messages = requests[1].body["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 3);
    assert_eq!(messages[1]["role"], "assistant");
    assert_eq!(messages[1]["content"][0]["type"], "thinking");
    assert_eq!(messages[1]["content"][0]["signature"], "sig_1");
    assert_eq!(messages[1]["content"][1]["text"], "我先建一下目录");
    assert_eq!(messages[1]["content"][2]["type"], "tool_use");
    assert_eq!(messages[1]["content"][2]["input"], json!({"path":"demo"}));
    assert_eq!(messages[2]["role"], "user");
    let result = &messages[2]["content"][0];
    assert_eq!(result["type"], "tool_result");
    assert_eq!(result["tool_use_id"], "toolu_1");
    assert_eq!(result["is_error"], false);
    assert_eq!(
        serde_json::from_str::<Value>(result["content"].as_str().unwrap()).unwrap(),
        json!({"result":{"path":"demo","created":true}})
    );

    let HistoryEntry::ModelReply(turn) = &agent.history()[1] else {
        panic!("应为模型回复");
    };
    assert_eq!(turn.text.as_deref(), Some("我先建一下目录"));
    assert!(turn.provider_state.is_some());
}

#[test]
fn messages_adapter_marks_tool_errors_and_rejects_abnormal_stop_reasons() {
    let (base, handle) = server(vec![
        (
            200,
            json!({
                "id":"msg_3","type":"message","role":"assistant","stop_reason":"tool_use",
                "content":[{"type":"tool_use","id":"toolu_err","name":"unknown","input":{"path":"x"}}]
            })
            .to_string(),
        ),
        (200, messages_text("工具不可用")),
    ]);
    let model = MessagesLlm::with_endpoint(
        &format!("{base}/v1/messages"),
        "test-only-key".into(),
        "test-model".into(),
        Duration::from_secs(2),
    )
    .unwrap();
    let mut agent = Agent::new(model, 2);
    assert_eq!(agent.run("执行工具".into()), Ok("工具不可用".into()));
    let requests = handle.join().unwrap();
    let result = &requests[1].body["messages"][2]["content"][0];
    assert_eq!(result["type"], "tool_result");
    assert_eq!(result["tool_use_id"], "toolu_err");
    assert_eq!(result["is_error"], true);
    assert_eq!(
        serde_json::from_str::<Value>(result["content"].as_str().unwrap()).unwrap(),
        json!({"error":"未知工具"})
    );

    for (status, body) in [
        (
            200,
            json!({"id":"m","type":"message","role":"assistant","stop_reason":"tool_use","content":[]}),
        ),
        (
            200,
            json!({"id":"m","type":"message","role":"assistant","stop_reason":"max_tokens","content":[{"type":"text","text":"截断"}]}),
        ),
        (
            200,
            json!({"id":"m","type":"message","role":"assistant","stop_reason":"end_turn","content":[]}),
        ),
        (500, json!({"type":"error","error":{"message":"boom"}})),
    ] {
        let (base, handle) = server(vec![(status, body.to_string())]);
        let mut model = MessagesLlm::with_endpoint(
            &format!("{base}/v1/messages"),
            "test-only-key".into(),
            "test-model".into(),
            Duration::from_secs(2),
        )
        .unwrap();
        assert!(model.chat(&history()).is_err(), "status {status} 应报错");
        handle.join().unwrap();
    }
}

#[test]
fn messages_adapter_sends_parallel_results_as_one_user_message_with_all_ids() {
    let (base, handle) = server(vec![
        (
            200,
            json!({
                "id":"msg_4","type":"message","role":"assistant","stop_reason":"tool_use",
                "content":[
                    {"type":"tool_use","id":"toolu_a","name":"create_directory","input":{"path":"a"}},
                    {"type":"tool_use","id":"toolu_b","name":"create_directory","input":{"path":"b"}}
                ]
            })
            .to_string(),
        ),
        (200, messages_text("20 和 23")),
    ]);
    let model = MessagesLlm::with_endpoint(
        &format!("{base}/v1/messages"),
        "test-only-key".into(),
        "test-model".into(),
        Duration::from_secs(2),
    )
    .unwrap();
    let dir = workspace("messages-parallel");
    let mut agent = Agent::with_tools(model, 2, rust_mini_agent::tools::ToolExecutor::new(&dir));
    assert_eq!(agent.run("创建两个目录".into()), Ok("20 和 23".into()));
    let requests = handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let messages = requests[1].body["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 3);
    assert_eq!(messages[1]["content"].as_array().unwrap().len(), 2);
    let results = messages[2]["content"].as_array().unwrap();
    assert_eq!(messages[2]["role"], "user");
    assert_eq!(results.len(), 2);
    assert_eq!(results[0]["tool_use_id"], "toolu_a");
    assert_eq!(results[1]["tool_use_id"], "toolu_b");
    assert_eq!(
        serde_json::from_str::<Value>(results[1]["content"].as_str().unwrap()).unwrap(),
        json!({"result":{"path":"b","created":true}})
    );
}

#[test]
fn adapters_send_mixed_process_text_to_the_model_but_never_return_it_as_answer() {
    let (base, handle) = server(vec![(200, messages_call())]);
    let mut model = MessagesLlm::with_endpoint(
        &format!("{base}/v1/messages"),
        "test-only-key".into(),
        "test-model".into(),
        Duration::from_secs(2),
    )
    .unwrap();
    let turn = model.chat(&history()).unwrap();
    assert_eq!(turn.final_text(), None);
    assert_eq!(turn.text.as_deref(), Some("我先建一下目录"));
    assert_eq!(turn.tool_calls[0].id, "toolu_1");
    handle.join().unwrap();

    let (base, handle) = server(vec![(200, responses_text("你好"))]);
    let mut model = ResponsesLlm::with_endpoint(
        &format!("{base}/v1/responses"),
        "test-only-key".into(),
        "test-model".into(),
        Duration::from_secs(2),
    )
    .unwrap();
    let turn = model.chat(&history()).unwrap();
    assert_eq!(turn.final_text(), Some("你好"));
    assert!(turn.tool_calls.is_empty());
    handle.join().unwrap();
}

#[test]
fn tool_call_batches_from_either_protocol_are_validated_as_a_whole() {
    let duplicated = json!({
        "id":"msg","type":"message","role":"assistant","stop_reason":"tool_use",
        "content":[
            {"type":"tool_use","id":"same","name":"create_directory","input":{"path":"a"}},
            {"type":"tool_use","id":"same","name":"create_directory","input":{"path":"b"}}
        ]
    })
    .to_string();
    let (base, handle) = server(vec![(200, duplicated)]);
    let mut model = MessagesLlm::with_endpoint(
        &format!("{base}/v1/messages"),
        "test-only-key".into(),
        "test-model".into(),
        Duration::from_secs(2),
    )
    .unwrap();
    assert!(model.chat(&history()).unwrap_err().contains("ID 不能重复"));
    handle.join().unwrap();

    let bad_args = json!({
        "id":"resp","status":"completed",
        "output":[
            {"id":"fc","call_id":"c1","type":"function_call","name":"write_file","arguments":"{\"path\":\"a.txt\"}"}
        ]
    })
    .to_string();
    let (base, handle) = server(vec![(200, bad_args)]);
    let mut model = ResponsesLlm::with_endpoint(
        &format!("{base}/v1/responses"),
        "test-only-key".into(),
        "test-model".into(),
        Duration::from_secs(2),
    )
    .unwrap();
    assert!(model.chat(&history()).unwrap_err().contains("工具参数"));
    handle.join().unwrap();
}
