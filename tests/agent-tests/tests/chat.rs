use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    thread,
    time::{Duration, Instant},
};

use rust_mini_agent::{
    agent::Agent,
    llm::{ChatLlm, LanguageModel},
    message::{HistoryEntry, Message, Role},
};
use serde_json::{Value, json};

// 本地服务替代真实接口，不需要密钥，不访问公网。
fn server(
    replies: Vec<(u16, String)>,
    delay: Duration,
) -> (String, thread::JoinHandle<Vec<Value>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("http://{}/chat/completions", listener.local_addr().unwrap());
    listener.set_nonblocking(true).unwrap();
    let handle = thread::spawn(move || {
        let mut requests = Vec::new();
        for (status, body) in replies {
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        assert!(Instant::now() < deadline, "未收到本地测试请求");
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(error) => panic!("本地服务失败：{error}"),
                }
            };
            // macOS 的已接受连接可能继承监听端的非阻塞状态。
            // 这里只让 accept 轮询；HTTP 请求读取需要阻塞并受读取超时约束。
            stream.set_nonblocking(false).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let mut reader = BufReader::new(&mut stream);
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            assert_eq!(line, "POST /chat/completions HTTP/1.1\r\n");
            let mut length = 0;
            let mut authenticated = false;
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
                if name.eq_ignore_ascii_case("authorization") {
                    authenticated = value.trim() == "Bearer test-only-key";
                }
            }
            assert!(authenticated);
            let mut bytes = vec![0; length];
            reader.read_exact(&mut bytes).unwrap();
            requests.push(serde_json::from_slice(&bytes).unwrap());
            drop(reader);
            thread::sleep(delay);
            // 超时用例中客户端可能已断开。
            let _ = write!(
                stream,
                "HTTP/1.1 {status} Test\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
        requests
    });
    (endpoint, handle)
}

fn client(endpoint: &str) -> ChatLlm {
    ChatLlm::with_endpoint(
        endpoint,
        "test-only-key".into(),
        "test-model".into(),
        Duration::from_secs(2),
    )
    .unwrap()
}

fn history() -> Vec<HistoryEntry> {
    vec![HistoryEntry::Message(Message {
        role: Role::User,
        content: "创建 notes 目录".into(),
    })]
}

fn temp_workspace(tag: &str) -> std::path::PathBuf {
    let path = std::env::temp_dir().join(format!(
        "rust-mini-agent-chat-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&path).unwrap();
    path
}

fn reply(content: Value, calls: Value, finish: &str) -> String {
    json!({"choices":[{"finish_reason":finish,"message":{
        "role":"assistant", "content":content, "tool_calls":calls,
    }}]})
    .to_string()
}

fn call(name: &str, arguments: &str) -> Value {
    json!({"id":"remote_call", "type":"function", "function":{
        "name":name, "arguments":arguments,
    }})
}

#[test]
fn real_http_adapter_round_trips_tool_request_and_result() {
    let workspace = temp_workspace("roundtrip");
    let (endpoint, server) = server(
        vec![
            (
                200,
                reply(
                    Value::Null,
                    json!([call("create_directory", r#"{"path":"notes"}"#)]),
                    "tool_calls",
                ),
            ),
            (200, reply(json!("目录已创建"), json!([]), "stop")),
        ],
        Duration::ZERO,
    );
    let mut agent = Agent::with_tools(
        client(&endpoint),
        3,
        rust_mini_agent::tools::ToolExecutor::new(&workspace),
    );
    assert_eq!(agent.run("创建 notes 目录".into()), Ok("目录已创建".into()));
    let requests = server.join().unwrap();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0]["model"], "test-model");
    assert_eq!(requests[0]["stream"], false);
    assert_eq!(requests[0]["messages"].as_array().unwrap().len(), 2);
    assert_eq!(requests[0]["messages"][0]["role"], "system");
    assert!(
        requests[0]["messages"][0]["content"]
            .as_str()
            .unwrap()
            .contains("test-model")
    );
    assert_eq!(
        requests[0]["messages"][1],
        json!({"role":"user","content":"创建 notes 目录"})
    );
    assert_eq!(
        requests[0]["tools"][0]["function"]["name"],
        "list_directory"
    );
    assert_eq!(requests[0]["tools"].as_array().unwrap().len(), 6);
    assert_eq!(requests[0]["tools"][5]["function"]["name"], "shell");
    assert_eq!(
        requests[0]["tools"][2]["function"]["parameters"]["required"],
        json!(["path", "content"])
    );
    let messages = requests[1]["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 4);
    assert_eq!(messages[0], requests[0]["messages"][0]);
    assert_eq!(messages[2]["tool_calls"][0]["id"], "remote_call");
    let args: Value = serde_json::from_str(
        messages[2]["tool_calls"][0]["function"]["arguments"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(args, json!({"path":"notes"}));
    assert_eq!(messages[3]["role"], "tool");
    assert_eq!(messages[3]["tool_call_id"], "remote_call");
    assert_eq!(
        serde_json::from_str::<Value>(messages[3]["content"].as_str().unwrap()).unwrap(),
        json!({"result":{"path":"notes","created":true}})
    );
    assert!(workspace.join("notes").is_dir());
    let _ = std::fs::remove_dir_all(&workspace);
}

#[test]
fn adapter_returns_plain_text_without_executing_a_tool() {
    let (endpoint, server) = server(
        vec![(200, reply(json!("你好"), json!([]), "stop"))],
        Duration::ZERO,
    );
    let mut agent = Agent::new(client(&endpoint), 1);
    assert_eq!(agent.run("你好".into()), Ok("你好".into()));
    assert_eq!(agent.history().len(), 2);
    server.join().unwrap();
}

#[test]
fn second_tool_request_is_executed_and_result_sent_to_model() {
    let workspace = temp_workspace("second");
    let (endpoint, server) = server(
        vec![
            (
                200,
                reply(
                    Value::Null,
                    json!([call("write_file", r#"{"path":"a.txt","content":"hello"}"#)]),
                    "tool_calls",
                ),
            ),
            (200, reply(json!("写好了"), json!([]), "stop")),
        ],
        Duration::ZERO,
    );
    let mut agent = Agent::with_tools(
        client(&endpoint),
        2,
        rust_mini_agent::tools::ToolExecutor::new(&workspace),
    );
    assert_eq!(agent.run("写文件".into()), Ok("写好了".into()));
    let requests = server.join().unwrap();
    let messages = &requests[1]["messages"];
    assert_eq!(
        messages[2]["tool_calls"][0]["function"]["name"],
        "write_file"
    );
    assert_eq!(messages[3]["tool_call_id"], "remote_call");
    assert_eq!(
        serde_json::from_str::<Value>(messages[3]["content"].as_str().unwrap()).unwrap(),
        json!({"result":{"path":"a.txt","bytes_written":5}})
    );
    let _ = std::fs::remove_dir_all(&workspace);
}

#[test]
fn system_prompt_stays_first_across_turns_and_new_sessions() {
    let (endpoint, server) = server(
        vec![
            (200, reply(json!("你好"), json!([]), "stop")),
            (200, reply(json!("这是第二轮"), json!([]), "stop")),
            (200, reply(json!("新会话"), json!([]), "stop")),
        ],
        Duration::ZERO,
    );
    let mut agent = Agent::new(client(&endpoint), 2);
    agent.run("旧会话第一问".into()).unwrap();
    agent.run("旧会话第二问".into()).unwrap();
    agent = Agent::new(client(&endpoint), 2);
    agent.run("新会话第一问".into()).unwrap();
    let requests = server.join().unwrap();
    for (request, expected_length) in requests.iter().zip([2, 4, 2]) {
        let messages = request["messages"].as_array().unwrap();
        assert_eq!(messages.len(), expected_length);
        assert_eq!(messages[0]["role"], "system");
        assert_eq!(
            messages
                .iter()
                .filter(|message| message["role"] == "system")
                .count(),
            1
        );
        assert_eq!(messages[0], requests[0]["messages"][0]);
    }
    assert_eq!(requests[2]["messages"][1]["content"], "新会话第一问");
    assert_eq!(agent.history().len(), 2);
}

#[test]
fn plain_text_accepts_absent_or_null_tool_calls() {
    for message in [
        json!({"role":"assistant", "content":"你好"}),
        json!({"role":"assistant", "content":"你好", "tool_calls":null}),
    ] {
        let body = json!({"choices":[{"finish_reason":"stop", "message":message}]}).to_string();
        let (endpoint, server) = server(vec![(200, body)], Duration::ZERO);
        assert!(
            matches!(client(&endpoint).chat(&history()), Ok(turn) if turn.final_text() == Some("你好"))
        );
        server.join().unwrap();
    }
}

#[test]
fn tool_failure_is_sent_back_with_the_same_call_id() {
    let workspace = temp_workspace("failure-id");
    let (endpoint, server) = server(
        vec![
            (
                200,
                reply(
                    Value::Null,
                    json!([call("read_file", r#"{"path":"missing.txt"}"#)]),
                    "tool_calls",
                ),
            ),
            (200, reply(json!("文件不存在"), json!([]), "stop")),
        ],
        Duration::ZERO,
    );
    let mut agent = Agent::with_tools(
        client(&endpoint),
        2,
        rust_mini_agent::tools::ToolExecutor::new(&workspace),
    );
    assert_eq!(agent.run("读文件".into()), Ok("文件不存在".into()));
    let requests = server.join().unwrap();
    let result = &requests[1]["messages"][3];
    assert_eq!(result["tool_call_id"], "remote_call");
    assert_eq!(
        serde_json::from_str::<Value>(result["content"].as_str().unwrap()).unwrap(),
        json!({"error":"文件不存在或无法读取"})
    );
    let _ = std::fs::remove_dir_all(&workspace);
}

#[test]
fn invalid_parameters_are_errors_and_never_executed() {
    for args in [
        "not-json",
        r#"{"path":1}"#,
        r#"{"path":"a","content":7}"#,
        r#"{"path":"a","content":"x","extra":3}"#,
        r#"{}"#,
    ] {
        let (endpoint, server) = server(
            vec![(
                200,
                reply(Value::Null, json!([call("write_file", args)]), "tool_calls"),
            )],
            Duration::ZERO,
        );
        let mut agent = Agent::new(client(&endpoint), 2);
        assert!(agent.run("写文件".into()).unwrap_err().contains("工具参数"));
        assert_eq!(agent.history().len(), 1);
        server.join().unwrap();
    }
}

#[test]
fn duplicate_call_ids_are_rejected_without_partial_execution() {
    let (endpoint, server) = server(
        vec![(
            200,
            reply(
                Value::Null,
                json!([
                    call("create_directory", r#"{"path":"x"}"#),
                    call("create_directory", r#"{"path":"y"}"#)
                ]),
                "tool_calls",
            ),
        )],
        Duration::ZERO,
    );
    let mut agent = Agent::new(client(&endpoint), 2);
    assert!(
        agent
            .run("建目录".into())
            .unwrap_err()
            .contains("ID 不能重复")
    );
    assert_eq!(agent.history().len(), 1);
    server.join().unwrap();
}

#[test]
fn multiple_calls_round_trip_in_one_assistant_message_with_all_results() {
    let workspace = temp_workspace("multi");
    let first = call("create_directory", r#"{"path":"a"}"#);
    let mut second = call("write_file", r#"{"path":"b.txt","content":"B"}"#);
    second["id"] = json!("second_id");
    let (endpoint, server) = server(
        vec![
            (
                200,
                reply(Value::Null, json!([first, second]), "tool_calls"),
            ),
            (200, reply(json!("都完成了"), json!([]), "stop")),
        ],
        Duration::ZERO,
    );
    let mut agent = Agent::with_tools(
        client(&endpoint),
        2,
        rust_mini_agent::tools::ToolExecutor::new(&workspace),
    );
    assert_eq!(agent.run("做两件事".into()), Ok("都完成了".into()));
    let requests = server.join().unwrap();
    assert_eq!(requests.len(), 2);
    let messages = requests[1]["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 5);
    let calls = messages[2]["tool_calls"].as_array().unwrap();
    assert_eq!(calls.len(), 2);
    for (index, (id, name, expected, args)) in [
        (
            "remote_call",
            "create_directory",
            json!({"path":"a","created":true}),
            json!({"path":"a"}),
        ),
        (
            "second_id",
            "write_file",
            json!({"path":"b.txt","bytes_written":1}),
            json!({"path":"b.txt","content":"B"}),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(calls[index]["id"], id);
        assert_eq!(calls[index]["function"]["name"], name);
        assert_eq!(
            serde_json::from_str::<Value>(calls[index]["function"]["arguments"].as_str().unwrap())
                .unwrap(),
            args
        );
        assert_eq!(messages[index + 3]["role"], "tool");
        assert_eq!(messages[index + 3]["tool_call_id"], id);
        assert_eq!(
            serde_json::from_str::<Value>(messages[index + 3]["content"].as_str().unwrap())
                .unwrap(),
            json!({"result":expected})
        );
    }
    let _ = std::fs::remove_dir_all(&workspace);
}

#[test]
fn invalid_second_call_prevents_partial_batch_execution() {
    let workspace = temp_workspace("invalid-batch");
    let mut invalid = call("write_file", r#"{"path":"b.txt"}"#);
    invalid["id"] = json!("invalid_id");
    let (endpoint, server) = server(
        vec![(
            200,
            reply(
                Value::Null,
                json!([call("create_directory", r#"{"path":"a"}"#), invalid]),
                "tool_calls",
            ),
        )],
        Duration::ZERO,
    );
    let mut agent = Agent::with_tools(
        client(&endpoint),
        2,
        rust_mini_agent::tools::ToolExecutor::new(&workspace),
    );
    assert!(
        agent
            .run("执行批次".into())
            .unwrap_err()
            .contains("工具参数")
    );
    assert_eq!(agent.history().len(), 1);
    assert!(!workspace.join("a").exists());
    let _ = std::fs::remove_dir_all(&workspace);
    server.join().unwrap();
}

#[test]
fn malformed_or_incomplete_responses_are_not_final_answers() {
    let cases = [
        "not-json".into(),
        json!({"choices":[]}).to_string(),
        reply(Value::Null, json!([]), "stop"),
        reply(json!("截断文本"), json!([]), "length"),
        reply(json!(""), json!([]), "stop"),
        reply(Value::Null, json!([]), "tool_calls"),
    ];
    for body in cases {
        let (endpoint, server) = server(vec![(200, body)], Duration::ZERO);
        assert!(client(&endpoint).chat(&history()).is_err());
        server.join().unwrap();
    }
}

#[test]
fn http_error_does_not_expose_server_body_or_key() {
    let (endpoint, server) = server(
        vec![(401, "test-only-key secret server body".into())],
        Duration::ZERO,
    );
    assert_eq!(
        client(&endpoint).chat(&history()).unwrap_err(),
        "HTTP 错误：401"
    );
    server.join().unwrap();
}

#[test]
fn request_timeout_is_reported() {
    let (endpoint, server) = server(
        vec![(200, reply(json!("迟到的回复"), json!([]), "stop"))],
        Duration::from_millis(200),
    );
    let mut model = ChatLlm::with_endpoint(
        &endpoint,
        "test-only-key".into(),
        "test-model".into(),
        Duration::from_millis(50),
    )
    .unwrap();
    assert_eq!(model.chat(&history()).unwrap_err(), "请求超时");
    server.join().unwrap();
}

#[test]
fn empty_history_is_rejected_before_network_access() {
    assert_eq!(
        client("http://127.0.0.1:1/chat/completions")
            .chat(&[])
            .unwrap_err(),
        "对话历史不能为空"
    );
}

#[test]
fn invalid_configuration_is_rejected() {
    let timeout = Duration::from_secs(1);
    let valid_endpoint = "https://api.example.com/v1/chat/completions";
    assert!(ChatLlm::with_endpoint(valid_endpoint, "".into(), "model".into(), timeout).is_err());
    assert!(ChatLlm::with_endpoint(valid_endpoint, "key".into(), " ".into(), timeout).is_err());
    assert!(
        ChatLlm::with_endpoint(
            valid_endpoint,
            "key\ninvalid".into(),
            "model".into(),
            timeout
        )
        .is_err()
    );
    assert!(
        ChatLlm::with_endpoint("http://example.com", "key".into(), "model".into(), timeout)
            .is_err()
    );
    assert!(
        ChatLlm::with_endpoint(valid_endpoint, "key".into(), "model".into(), Duration::ZERO)
            .is_err()
    );
}

#[test]
fn valid_single_call_preserves_id_name_and_arguments() {
    let (endpoint, server) = server(
        vec![(
            200,
            reply(
                Value::Null,
                json!([call("read_file", r#"{"path":"note.txt"}"#)]),
                "tool_calls",
            ),
        )],
        Duration::ZERO,
    );
    assert!(matches!(client(&endpoint).chat(&history()), Ok(turn)
        if turn.tool_calls.len() == 1 && turn.tool_calls[0].id == "remote_call" && turn.tool_calls[0].name == "read_file" && turn.tool_calls[0].args == serde_json::json!({"path":"note.txt"})));
    server.join().unwrap();
}

struct FileWorkspace(std::path::PathBuf);
impl FileWorkspace {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "rust-mini-agent-wire-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for FileWorkspace {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn http_file_write_read_and_edit_return_structured_results_with_matching_ids() {
    let dir = FileWorkspace::new();
    let wire = |id: &str, name: &str, args: Value| json!({"id":id,"type":"function","function":{"name":name,"arguments":args.to_string()}});
    let (endpoint, server) = server(
        vec![
            (
                200,
                reply(
                    Value::Null,
                    json!([wire(
                        "w",
                        "write_file",
                        json!({"path":"note.txt","content":"hello Rust"})
                    )]),
                    "tool_calls",
                ),
            ),
            (
                200,
                reply(
                    Value::Null,
                    json!([wire("r", "read_file", json!({"path":"note.txt"}))]),
                    "tool_calls",
                ),
            ),
            (
                200,
                reply(
                    Value::Null,
                    json!([wire(
                        "e",
                        "edit_file",
                        json!({"path":"note.txt","old_text":"Rust","new_text":"Agent"})
                    )]),
                    "tool_calls",
                ),
            ),
            (200, reply(json!("已修改"), json!([]), "stop")),
        ],
        Duration::ZERO,
    );
    let mut agent = Agent::with_tools(
        client(&endpoint),
        4,
        rust_mini_agent::tools::ToolExecutor::new(&dir.0),
    );
    assert_eq!(
        agent.run("创建笔记，再读取并修改".into()).unwrap(),
        "已修改"
    );
    assert_eq!(
        std::fs::read_to_string(dir.0.join("note.txt")).unwrap(),
        "hello Agent"
    );
    let requests = server.join().unwrap();
    let messages = requests[3]["messages"].as_array().unwrap();
    for (index, id) in [(3, "w"), (5, "r"), (7, "e")] {
        assert_eq!(messages[index]["tool_call_id"], id);
    }
    let read: Value = serde_json::from_str(messages[5]["content"].as_str().unwrap()).unwrap();
    assert_eq!(read["result"]["content"], "hello Rust");
    let edit: Value = serde_json::from_str(messages[7]["content"].as_str().unwrap()).unwrap();
    assert_eq!(edit["result"]["replacements"], 1);
    assert_eq!(
        serde_json::from_str::<Value>(
            messages[2]["tool_calls"][0]["function"]["arguments"]
                .as_str()
                .unwrap()
        )
        .unwrap(),
        json!({"path":"note.txt","content":"hello Rust"})
    );
}

#[test]
fn malformed_second_file_call_prevents_the_first_write() {
    let dir = FileWorkspace::new();
    let (endpoint, server) = server(
        vec![(
            200,
            reply(
                Value::Null,
                json!([
                    {"id":"w","type":"function","function":{"name":"write_file","arguments":r#"{"path":"note.txt","content":"must not write"}"#}},
                    {"id":"e","type":"function","function":{"name":"edit_file","arguments":r#"{"path":"note.txt","old_text":7,"new_text":"bad"}"#}}
                ]),
                "tool_calls",
            ),
        )],
        Duration::ZERO,
    );
    let mut agent = Agent::with_tools(
        client(&endpoint),
        2,
        rust_mini_agent::tools::ToolExecutor::new(&dir.0),
    );
    assert!(
        agent
            .run("修改文件".into())
            .unwrap_err()
            .contains("工具参数")
    );
    assert!(!dir.0.join("note.txt").exists());
    assert_eq!(agent.history().len(), 1);
    server.join().unwrap();
}

#[test]
fn mixed_content_and_tool_calls_keep_process_text_in_replayed_history() {
    let mixed = json!({"choices":[{"finish_reason":"tool_calls","message":{
        "role":"assistant", "content":"我先算一下",
        "tool_calls":[call("create_directory", r#"{"path":"x"}"#)]
    }}]})
    .to_string();
    let (endpoint, server) = server(
        vec![
            (200, mixed),
            (200, reply(json!("结果是 5"), json!([]), "stop")),
        ],
        Duration::ZERO,
    );
    let workspace = temp_workspace("mixed");
    let mut agent = Agent::with_tools(
        client(&endpoint),
        2,
        rust_mini_agent::tools::ToolExecutor::new(&workspace),
    );
    assert_eq!(agent.run("建个目录".into()), Ok("结果是 5".into()));
    let requests = server.join().unwrap();
    assert_eq!(requests[1]["messages"][2]["content"], "我先算一下");
    assert_eq!(
        requests[1]["messages"][2]["tool_calls"][0]["id"],
        "remote_call"
    );
}

#[test]
fn extra_body_fields_come_from_the_caller() {
    let (endpoint, server) = server(
        vec![
            (200, reply(json!("你好"), json!([]), "stop")),
            (200, reply(json!("你好"), json!([]), "stop")),
        ],
        Duration::ZERO,
    );
    let model = ChatLlm::with_endpoint(
        &endpoint,
        "test-only-key".into(),
        "test-model".into(),
        Duration::from_secs(2),
    )
    .unwrap();
    let mut agent = Agent::new(model, 1);
    assert_eq!(agent.run("你好".into()), Ok("你好".into()));
    // 未传 extra_body 时，请求体里没有任何服务商特有字段。
    let default_model = ChatLlm::with_endpoint(
        &endpoint,
        "test-only-key".into(),
        "test-model".into(),
        Duration::from_secs(2),
    )
    .unwrap()
    .with_extra_body(Some(json!({"thinking":{"type":"disabled"}})))
    .unwrap();
    let mut agent = Agent::new(default_model, 1);
    assert_eq!(agent.run("你好".into()), Ok("你好".into()));
    let requests = server.join().unwrap();
    assert!(requests[0].get("thinking").is_none());
    assert_eq!(requests[1]["thinking"]["type"], "disabled");
    assert_eq!(requests[1]["model"], "test-model");
}
