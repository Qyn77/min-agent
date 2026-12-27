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
    assert_eq!(definitions.as_array().unwrap().len(), 6);
    let mut names = std::collections::HashSet::new();
    for tool in definitions.as_array().unwrap() {
        let spec = &tool["function"];
        let name = spec["name"].as_str().unwrap();
        assert!(names.insert(name));
        assert!(!spec["description"].as_str().unwrap().is_empty());
        assert_eq!(spec["parameters"]["additionalProperties"], false);
        let args = match name {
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
            "shell" => json!({"command":"echo ok"}),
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
fn removed_demo_tools_are_no_longer_registered() {
    for name in ["add", "subtract", "multiply", "divide", "current_time"] {
        assert_eq!(tools::execute(name, &json!({})), Err("未知工具".into()));
        assert!(tools::metadata().iter().all(|tool| tool.name != name));
    }
}

#[test]
fn shell_tool_returns_exit_code_stdout_stderr_and_working_directory() {
    let dir = TestDir::new();
    let executor = dir.executor();
    let result = executor
        .execute(
            "shell",
            &json!({"command":"printf 'hello'; printf 'oops' >&2; exit 0"}),
        )
        .unwrap();
    assert_eq!(result["exit_code"], 0);
    assert_eq!(result["timed_out"], false);
    assert_eq!(result["stdout"], "hello");
    assert_eq!(result["stderr"], "oops");
    assert!(result["duration_ms"].is_number());

    let pwd = executor
        .execute("shell", &json!({"command":"pwd"}))
        .unwrap();
    let expected = fs::canonicalize(dir.0.join("workspace")).unwrap();
    assert_eq!(
        pwd["stdout"].as_str().unwrap().trim(),
        expected.to_str().unwrap()
    );

    let failed = executor
        .execute("shell", &json!({"command":"exit 3"}))
        .unwrap();
    assert_eq!(failed["exit_code"], 3);
    assert_eq!(failed["timed_out"], false);
}

#[test]
fn shell_tool_times_out_and_rejects_dangerous_or_out_of_workspace_commands() {
    let dir = TestDir::new();
    let executor = dir.executor();
    let timed = executor
        .execute("shell", &json!({"command":"sleep 5","timeout_seconds":1}))
        .unwrap();
    assert_eq!(timed["timed_out"], true);
    assert!(timed["exit_code"].is_null());

    for command in [
        "sudo rm -rf x",
        "cd .. && pwd",
        "ls ../",
        "echo hi > /etc/passwd",
        "cat /etc/hosts",
        "chmod 777 x",
        "su root",
    ] {
        assert!(
            executor
                .execute("shell", &json!({"command":command}))
                .is_err(),
            "{command}"
        );
    }
    for args in [
        json!({"command":""}),
        json!({"command":"echo ok","timeout_seconds":0}),
        json!({"command":"echo ok","timeout_seconds":999}),
        json!({"command":"echo ok","extra":1}),
        json!({"command":7}),
        json!({}),
    ] {
        assert!(executor.execute("shell", &args).is_err(), "{args}");
    }
}

#[test]
fn shell_tool_truncates_large_output_without_hanging() {
    let dir = TestDir::new();
    let executor = dir.executor();
    let result = executor
        .execute(
            "shell",
            &json!({"command":"yes x | head -n 20000","timeout_seconds":10}),
        )
        .unwrap();
    assert_eq!(result["exit_code"], 0);
    assert_eq!(result["stdout"].as_str().unwrap().len(), 16 * 1024);
}

#[test]
fn shell_tool_does_not_inherit_llm_secrets() {
    let dir = TestDir::new();
    let executor = dir.executor();
    let result = executor
        .execute("shell", &json!({"command":"env"}))
        .unwrap();
    let output = result["stdout"].as_str().unwrap();
    assert!(!output.contains("LLM_API_KEY="));
    assert!(!output.contains("DEEPSEEK_API_KEY="));
    assert!(!output.contains("OPENAI_API_KEY="));
}

#[test]
fn parameters_validate_each_tool_without_touching_files() {
    for (name, args) in [
        ("shell", r#"{"command":7}"#),
        ("read_file", r#"{"path":7}"#),
        ("write_file", r#"{"path":"x"}"#),
        ("edit_file", r#"{"path":"x","old_text":1,"new_text":"y"}"#),
        ("create_directory", "[]"),
        ("list_directory", "not-json"),
    ] {
        assert!(tools::parse_arguments(name, args).is_err());
    }
    assert_eq!(
        tools::parse_arguments("list_directory", r#"{"path":"."}"#).unwrap(),
        json!({"path":"."})
    );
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
    assert!(
        ToolExecutor::new(dir.0.join("root-link"))
            .execute("shell", &json!({"command":"pwd"}))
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
        call("shell", "shell", json!({"command":"cat note.txt"})),
        ModelReply::Text("文件已创建并修改".into()),
    ];
    let mut agent = Agent::with_tools(FakeLlm::new(responses), 6, dir.executor());
    agent.run("创建、读取并修改笔记".into()).unwrap();
    assert_eq!(
        fs::read_to_string(dir.0.join("workspace/note.txt")).unwrap(),
        "学习 Agent"
    );
    assert!(
        matches!(&agent.history()[4], HistoryEntry::ToolResult(result) if result.outcome.as_ref().unwrap()["content"]=="学习 Rust")
    );
    assert!(
        matches!(&agent.history()[8], HistoryEntry::ToolResult(result) if result.outcome.as_ref().unwrap()["content"]=="学习 Agent")
    );
    assert!(
        matches!(&agent.history()[10], HistoryEntry::ToolResult(result) if result.outcome.as_ref().unwrap()["stdout"]=="学习 Agent")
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
