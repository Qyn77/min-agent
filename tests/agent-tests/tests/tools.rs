use rust_mini_agent::{
    agent::Agent,
    llm::FakeLlm,
    message::{HistoryEntry, ModelReply, ToolCall},
    session,
    tools::{self, ToolExecutor},
};
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

static NEXT: AtomicU64 = AtomicU64::new(0);
struct TestDir(PathBuf);
impl TestDir {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "rust-mini-agent-tools-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn executor(&self) -> ToolExecutor {
        ToolExecutor::new(self.0.join("workspace"))
    }
}
impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn every_advertised_tool_has_working_schema_and_execution() {
    let dir = TestDir::new();
    let executor = dir.executor();
    let definitions = tools::definitions();
    assert_eq!(definitions.as_array().unwrap().len(), 10);
    let mut names = std::collections::HashSet::new();
    for tool in definitions.as_array().unwrap() {
        let spec = &tool["function"];
        let name = spec["name"].as_str().unwrap();
        assert!(names.insert(name));
        assert!(!spec["description"].as_str().unwrap().is_empty());
        assert_eq!(spec["parameters"]["additionalProperties"], false);
        let args = match name {
            "add" | "subtract" | "multiply" | "divide" => json!({"a":8,"b":3}),
            "current_time" => json!({}),
            "list_directory" => json!({"path":"."}),
            "create_directory" => json!({"path":"sub"}),
            "write_file" => json!({"path":"new.txt","content":"你好"}),
            "read_file" | "edit_file" => {
                executor
                    .execute(
                        "write_file",
                        &json!({"path":format!("{name}.txt"),"content":"before"}),
                    )
                    .unwrap();
                if name == "read_file" {
                    json!({"path":"read_file.txt"})
                } else {
                    json!({"path":"edit_file.txt","old_text":"before","new_text":"after"})
                }
            }
            _ => panic!("新工具需补充验收：{name}"),
        };
        assert_eq!(
            tools::parse_arguments(name, &args.to_string()).unwrap(),
            args
        );
        for key in spec["parameters"]["required"].as_array().unwrap() {
            assert!(args.get(key.as_str().unwrap()).is_some());
        }
        executor.execute(name, &args).unwrap();
    }
}

#[test]
fn arithmetic_preserves_order_limits_and_integer_division() {
    for (name, a, b, result) in [
        ("add", 8, 3, 11),
        ("subtract", 3, 8, -5),
        ("multiply", -3, 8, -24),
        ("divide", -8, 3, -2),
    ] {
        assert_eq!(
            tools::execute(name, &json!({"a":a,"b":b})),
            Ok(json!(result))
        );
    }
    for (name, a, b) in [
        ("add", i64::MAX, 1),
        ("subtract", i64::MIN, 1),
        ("multiply", i64::MAX, 2),
        ("divide", i64::MIN, -1),
    ] {
        assert_eq!(
            tools::execute(name, &json!({"a":a,"b":b})),
            Err("整数溢出".into())
        );
    }
    assert_eq!(
        tools::execute("divide", &json!({"a":1,"b":0})),
        Err("除数不能为零".into())
    );
    assert_eq!(
        tools::execute("unknown", &json!({})),
        Err("未知工具".into())
    );
    for args in [
        json!({}),
        json!({"a":1}),
        json!({"a":1,"b":"2"}),
        json!({"a":1,"b":2,"extra":3}),
        json!([]),
    ] {
        assert!(tools::execute("add", &args).is_err());
    }
}

#[test]
fn parameters_validate_each_tool_without_touching_files() {
    for (name, args) in [
        ("current_time", r#"{"extra":1}"#),
        ("read_file", r#"{"path":7}"#),
        ("write_file", r#"{"path":"x"}"#),
        ("edit_file", r#"{"path":"x","old_text":1,"new_text":"y"}"#),
        ("create_directory", "[]"),
        ("list_directory", "not-json"),
    ] {
        assert!(tools::parse_arguments(name, args).is_err());
    }
    assert_eq!(
        tools::parse_arguments("subtract", r#"{"a":3,"b":-8}"#).unwrap(),
        json!({"a":3,"b":-8})
    );
}

#[test]
fn time_tool_returns_a_real_utc_timestamp() {
    let before = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let result = tools::execute("current_time", &json!({})).unwrap();
    let after = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    assert!((before..=after).contains(&result["unix_seconds"].as_u64().unwrap()));
    assert_eq!(result["timezone"], "UTC");
}

#[test]
fn create_read_edit_and_list_preserve_unicode_and_nested_paths() {
    let dir = TestDir::new();
    let executor = dir.executor();
    executor
        .execute("create_directory", &json!({"path":"笔记/子目录"}))
        .unwrap();
    let result = executor
        .execute(
            "write_file",
            &json!({"path":"笔记/计划.md","content":"你好 Rust\n第二行\n"}),
        )
        .unwrap();
    assert_eq!(result["bytes_written"], "你好 Rust\n第二行\n".len());
    assert_eq!(
        executor
            .execute("read_file", &json!({"path":"笔记/计划.md"}))
            .unwrap()["content"],
        "你好 Rust\n第二行\n"
    );
    executor
        .execute(
            "edit_file",
            &json!({"path":"笔记/计划.md","old_text":"Rust","new_text":"Agent"}),
        )
        .unwrap();
    assert_eq!(
        fs::read_to_string(dir.0.join("workspace/笔记/计划.md")).unwrap(),
        "你好 Agent\n第二行\n"
    );
    let entries = executor
        .execute("list_directory", &json!({"path":"笔记"}))
        .unwrap();
    assert_eq!(entries["entries"].as_array().unwrap().len(), 2);
    assert!(
        entries["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["name"] == "子目录" && item["kind"] == "directory")
    );
}

#[test]
fn overwrite_ambiguous_edit_missing_match_and_empty_match_leave_file_unchanged() {
    let dir = TestDir::new();
    let executor = dir.executor();
    executor
        .execute(
            "write_file",
            &json!({"path":"x","content":"aaa\n你好\n你好"}),
        )
        .unwrap();
    let path = dir.0.join("workspace/x");
    let before = fs::read(&path).unwrap();
    assert!(
        executor
            .execute("write_file", &json!({"path":"x","content":"overwrite"}))
            .is_err()
    );
    for old in ["", "missing", "你好", "aa"] {
        assert!(
            executor
                .execute(
                    "edit_file",
                    &json!({"path":"x","old_text":old,"new_text":"changed"})
                )
                .is_err()
        );
        assert_eq!(fs::read(&path).unwrap(), before);
    }
    assert!(!dir.0.join("workspace/.x.agent-tmp").exists());
}

#[test]
fn absolute_and_parent_paths_cannot_read_or_change_outside_workspace() {
    let dir = TestDir::new();
    let executor = dir.executor();
    let outside = dir.0.join("outside.txt");
    fs::write(&outside, "private").unwrap();
    for path in [
        "../outside.txt".to_string(),
        "sub/../../outside.txt".into(),
        outside.to_str().unwrap().into(),
    ] {
        for name in [
            "read_file",
            "list_directory",
            "create_directory",
            "write_file",
            "edit_file",
        ] {
            let args = match name {
                "write_file" => json!({"path":path,"content":"bad"}),
                "edit_file" => json!({"path":path,"old_text":"private","new_text":"bad"}),
                _ => json!({"path":path}),
            };
            assert!(executor.execute(name, &args).is_err(), "{name}");
        }
    }
    assert_eq!(fs::read_to_string(outside).unwrap(), "private");
}

#[cfg(unix)]
#[test]
fn symlink_file_directory_root_and_temp_are_not_followed() {
    use std::os::unix::fs::symlink;
    let dir = TestDir::new();
    let executor = dir.executor();
    fs::create_dir(dir.0.join("workspace")).unwrap();
    fs::write(dir.0.join("outside"), "private").unwrap();
    symlink(dir.0.join("outside"), dir.0.join("workspace/link")).unwrap();
    symlink(&dir.0, dir.0.join("workspace/escape")).unwrap();
    for path in ["link", "escape/outside"] {
        assert!(
            executor
                .execute("read_file", &json!({"path":path}))
                .is_err()
        );
        assert!(
            executor
                .execute("write_file", &json!({"path":path,"content":"bad"}))
                .is_err()
        );
        assert!(
            executor
                .execute(
                    "edit_file",
                    &json!({"path":path,"old_text":"private","new_text":"bad"})
                )
                .is_err()
        );
    }
    symlink(&dir.0, dir.0.join("root-link")).unwrap();
    assert!(
        ToolExecutor::new(dir.0.join("root-link"))
            .execute("read_file", &json!({"path":"outside"}))
            .is_err()
    );
    symlink(dir.0.join("outside"), dir.0.join("workspace/.x.agent-tmp")).unwrap();
    assert!(
        executor
            .execute("write_file", &json!({"path":"x","content":"bad"}))
            .is_err()
    );
    assert_eq!(
        fs::read_to_string(dir.0.join("outside")).unwrap(),
        "private"
    );
    let listed = executor
        .execute("list_directory", &json!({"path":"."}))
        .unwrap();
    assert!(
        listed["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["name"] == "link" && item["kind"] == "symlink")
    );
}

#[test]
fn size_utf8_and_directory_limits_report_errors_without_destroying_files() {
    let dir = TestDir::new();
    let executor = dir.executor();
    executor
        .execute("create_directory", &json!({"path":"."}))
        .unwrap();
    let root = dir.0.join("workspace");
    fs::write(root.join("large"), vec![b'x'; 65537]).unwrap();
    fs::write(root.join("binary"), [0xff, 0xfe]).unwrap();
    for path in ["large", "binary", "missing", "."] {
        assert!(
            executor
                .execute("read_file", &json!({"path":path}))
                .is_err()
        );
    }
    assert!(
        executor
            .execute(
                "write_file",
                &json!({"path":"new","content":"x".repeat(65537)})
            )
            .is_err()
    );
    assert!(!root.join("new").exists());
    assert!(
        executor
            .execute("write_file", &json!({"path":".","content":"bad"}))
            .is_err()
    );
    assert!(!dir.0.join(".workspace.agent-tmp").exists());
    executor
        .execute("write_file", &json!({"path":"x","content":"before"}))
        .unwrap();
    assert!(
        executor
            .execute(
                "edit_file",
                &json!({"path":"x","old_text":"before","new_text":"x".repeat(65537)})
            )
            .is_err()
    );
    assert_eq!(fs::read_to_string(root.join("x")).unwrap(), "before");
    fs::create_dir(root.join("many")).unwrap();
    for i in 0..201 {
        fs::write(root.join(format!("many/{i}")), "").unwrap();
    }
    assert!(
        executor
            .execute("list_directory", &json!({"path":"many"}))
            .is_err()
    );
}

#[test]
fn occupied_temp_and_missing_parent_do_not_partially_create_files() {
    let dir = TestDir::new();
    let executor = dir.executor();
    executor
        .execute("create_directory", &json!({"path":"."}))
        .unwrap();
    let temp = dir.0.join("workspace/.x.agent-tmp");
    fs::write(&temp, "keep").unwrap();
    assert!(
        executor
            .execute("write_file", &json!({"path":"x","content":"new"}))
            .is_err()
    );
    assert_eq!(fs::read_to_string(&temp).unwrap(), "keep");
    assert!(!dir.0.join("workspace/x").exists());
    assert!(
        executor
            .execute("write_file", &json!({"path":"missing/x","content":"new"}))
            .is_err()
    );
    assert!(!dir.0.join("workspace/missing").exists());
}

#[test]
fn agent_file_workflow_and_session_restore_do_not_repeat_writes() {
    let dir = TestDir::new();
    let call = |id: &str, name: &str, args: Value| {
        ModelReply::ToolCalls(vec![ToolCall {
            id: id.into(),
            name: name.into(),
            args,
        }])
    };
    let responses = vec![
        call(
            "write",
            "write_file",
            json!({"path":"note.txt","content":"学习 Rust"}),
        ),
        call("read", "read_file", json!({"path":"note.txt"})),
        call(
            "edit",
            "edit_file",
            json!({"path":"note.txt","old_text":"Rust","new_text":"Agent"}),
        ),
        call("read2", "read_file", json!({"path":"note.txt"})),
        ModelReply::Text("文件已创建并修改".into()),
    ];
    let mut agent = Agent::with_tools(FakeLlm::new(responses), 5, dir.executor());
    agent.run("创建、读取并修改笔记".into()).unwrap();
    assert_eq!(
        fs::read_to_string(dir.0.join("workspace/note.txt")).unwrap(),
        "学习 Agent"
    );
    assert!(
        matches!(&agent.history()[4],HistoryEntry::ToolResult(result) if result.outcome.as_ref().unwrap()["content"]=="学习 Rust")
    );
    assert!(
        matches!(&agent.history()[8],HistoryEntry::ToolResult(result) if result.outcome.as_ref().unwrap()["content"]=="学习 Agent")
    );
    let store = session::SessionStore::new(dir.0.join("sessions"));
    let saved = store.create("文件工具").unwrap();
    store.save(&saved.metadata.id, agent.history()).unwrap();
    let mut restored = Agent::with_tools(
        FakeLlm::new(vec![ModelReply::Text("已恢复".into())]),
        1,
        dir.executor(),
    );
    restored
        .restore_history(store.load(&saved.metadata.id).unwrap().history)
        .unwrap();
    restored.run("继续".into()).unwrap();
    assert_eq!(
        fs::read_to_string(dir.0.join("workspace/note.txt")).unwrap(),
        "学习 Agent"
    );
}
