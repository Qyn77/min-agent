use rust_mini_agent::{
    agent::Agent,
    cli::run_chat,
    llm::{FakeLlm, LanguageModel},
    message::{AssistantTurn, HistoryEntry, Message, ModelReply, Role, ToolCall},
    session::{self, SessionStore},
};
use std::{
    fs,
    io::{self, BufRead, Cursor, Read},
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT: AtomicU64 = AtomicU64::new(0);
struct TestDir(PathBuf);
impl TestDir {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "rust-mini-agent-cli-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn store(&self) -> SessionStore {
        SessionStore::new(&self.0)
    }
}
impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct ContextModel;
impl LanguageModel for ContextModel {
    fn chat(&mut self, history: &[HistoryEntry]) -> Result<AssistantTurn, String> {
        let questions: Vec<_> = history
            .iter()
            .filter_map(|entry| match entry {
                HistoryEntry::Message(message) if matches!(message.role, Role::User) => {
                    Some(message.content.as_str())
                }
                _ => None,
            })
            .collect();
        Ok(ModelReply::Text(questions.join("、")).into())
    }
}

fn chat(dir: &TestDir, input: &str) -> String {
    let mut output = Vec::new();
    run_chat(
        input.as_bytes(),
        &mut output,
        Agent::new(ContextModel, 2),
        dir.store(),
    )
    .unwrap();
    String::from_utf8(output).unwrap()
}

#[test]
fn command_flow_switches_saved_histories_without_mixing_context() {
    let dir = TestDir::new();
    let a = dir.store().create("会话 A").unwrap();
    let b = dir.store().create("会话 B").unwrap();
    let output = chat(
        &dir,
        &format!(
            "/switch {}\n苹果\n/switch {}\n香蕉\n/switch {}\n继续\n/sessions\n/exit\n",
            a.metadata.id, b.metadata.id, a.metadata.id
        ),
    );
    assert!(output.contains("助手：苹果、继续"));
    assert!(output.contains("助手：香蕉\n"));
    assert!(!output.contains("苹果、香蕉"));
    assert!(output.contains(&format!("* {} | 会话 A", a.metadata.id)));
    assert_eq!(dir.store().load(&a.metadata.id).unwrap().history.len(), 4);
    assert_eq!(dir.store().load(&b.metadata.id).unwrap().history.len(), 2);
    // 新进程式入口仍然能选出旧会话并继续。
    let restarted = chat(&dir, &format!("/switch {}\n重启\n/exit\n", a.metadata.id));
    assert!(restarted.contains("助手：苹果、继续、重启"));
}

#[test]
fn completed_answers_save_before_new_clear_load_and_exit() {
    let dir = TestDir::new();
    let output = chat(
        &dir,
        "/new A\n问题\n/new B\n新问题\n/clear\n清空后\n/exit\n",
    );
    assert!(!output.contains("命令失败"));
    assert!(!output.contains("自动保存失败"));
    let sessions = dir.store().list().unwrap();
    assert_eq!(sessions.len(), 4);
    for name in ["A", "B"] {
        let item = sessions.iter().find(|item| item.name == name).unwrap();
        assert_eq!(dir.store().load(&item.id).unwrap().history.len(), 2);
    }
    assert_eq!(
        sessions
            .iter()
            .filter(|item| !dir.store().load(&item.id).unwrap().history.is_empty())
            .count(),
        3
    );
}

#[test]
fn failed_auto_save_blocks_every_leaving_command_and_eof_reports_error() {
    let dir = TestDir::new();
    let a = dir.store().create("A").unwrap();
    let b = dir.store().create("B").unwrap();
    let path = dir.0.join(format!("{}.json", a.metadata.id));
    let before = fs::read(&path).unwrap();
    let temp = path.with_extension("json.tmp");
    fs::write(&temp, "keep").unwrap();
    let mut output = Vec::new();
    let input = format!(
        "/switch {}\n问题\n/save\n/new C\n/switch {}\n/clear\n/load\n/exit\n继续\n/sessions\n",
        a.metadata.id, b.metadata.id
    );
    let error = run_chat(
        input.as_bytes(),
        &mut output,
        Agent::new(ContextModel, 2),
        dir.store(),
    )
    .unwrap_err();
    let output = String::from_utf8(output).unwrap();
    assert_eq!(output.matches("自动保存失败").count(), 2);
    assert_eq!(output.matches("保存失败，已保留当前会话").count(), 5);
    assert!(output.contains("助手：问题、继续"));
    assert!(output.contains("当前会话有未保存内容。"));
    assert!(error.contains("输入已结束"));
    assert!(error.contains(&a.metadata.id));
    assert_eq!(fs::read(path).unwrap(), before);
    assert_eq!(fs::read_to_string(temp).unwrap(), "keep");
    assert!(
        !dir.store()
            .list()
            .unwrap()
            .iter()
            .any(|item| item.name == "C")
    );
    assert!(dir.store().load(&b.metadata.id).unwrap().history.is_empty());
}

#[test]
fn invalid_commands_and_failed_switch_do_not_reach_the_model() {
    let dir = TestDir::new();
    let mut output = Vec::new();
    // 无预设回复：若命令意外交给模型，此入口就会失败。
    run_chat("/new\n/switch\n/switch missing\n/switch ../outside\n/save extra\n/unknown\n/sessions\n/clear\n/exit\n".as_bytes(), &mut output, Agent::new(FakeLlm::empty(), 2), dir.store()).unwrap();
    let output = String::from_utf8(output).unwrap();
    assert_eq!(output.matches("命令失败").count(), 6);
    assert_eq!(dir.store().list().unwrap().len(), 2);
}

#[test]
fn legacy_load_imports_and_continues_without_changing_original() {
    let dir = TestDir::new();
    let history = vec![
        HistoryEntry::Message(Message {
            role: Role::User,
            content: "旧问题".into(),
        }),
        HistoryEntry::model_reply(ModelReply::Text("旧回答".into())),
    ];
    let path = dir.0.join("current.json");
    session::save(&path, &history).unwrap();
    let before = fs::read(&path).unwrap();
    let output = chat(&dir, "/load\n新问题\n/exit\n");
    assert!(output.contains("助手：旧问题、新问题"));
    assert_eq!(fs::read(path).unwrap(), before);
    let imported = dir
        .store()
        .list()
        .unwrap()
        .into_iter()
        .find(|item| item.name == "旧存档导入")
        .unwrap();
    assert_eq!(dir.store().load(&imported.id).unwrap().history.len(), 4);
}

#[test]
fn listing_is_sorted_ignores_legacy_and_temp_but_reports_corruption() {
    let dir = TestDir::new();
    assert!(
        SessionStore::new(dir.0.join("missing"))
            .list()
            .unwrap()
            .is_empty()
    );
    let a = dir.store().create("A").unwrap();
    let b = dir.store().create("B").unwrap();
    let path = dir.0.join(format!("{}.json", b.metadata.id));
    let mut value: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    value["metadata"]["updated_at"] = serde_json::json!(u64::MAX);
    fs::write(path, value.to_string()).unwrap();
    fs::write(dir.0.join("current.json"), "legacy").unwrap();
    fs::write(dir.0.join("leftover.json.tmp"), "temporary").unwrap();
    let items = dir.store().list().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].id, b.metadata.id);
    assert_eq!(items[1].id, a.metadata.id);
    fs::write(dir.0.join("broken.json"), "broken").unwrap();
    let output = chat(
        &dir,
        &format!("/sessions\n/switch {}\n问题\n/save\n/exit\n", a.metadata.id),
    );
    assert!(output.contains("无法列出会话 broken"));
    assert!(output.contains("助手：问题"));
}

// 在读取第 4 条命令前修复临时文件占用，避免线程竞争和 sleep。
struct RepairingInput {
    inner: Cursor<Vec<u8>>,
    temp: PathBuf,
    lines: usize,
}
impl Read for RepairingInput {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.inner.read(buffer)
    }
}
impl BufRead for RepairingInput {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        self.inner.fill_buf()
    }
    fn consume(&mut self, amount: usize) {
        self.inner.consume(amount);
    }
    fn read_line(&mut self, buffer: &mut String) -> io::Result<usize> {
        self.lines += 1;
        if self.lines == 4 {
            fs::remove_file(&self.temp)?;
        }
        self.inner.read_line(buffer)
    }
}

#[test]
fn repaired_storage_retries_before_switch_new_clear_load_exit_save_and_eof() {
    for command in ["switch", "new", "clear", "load", "exit", "save", "eof"] {
        let dir = TestDir::new();
        let a = dir.store().create("A").unwrap();
        let b = dir.store().create("B").unwrap();
        session::save(dir.0.join("current.json"), &[]).unwrap();
        let temp = dir.0.join(format!("{}.json.tmp", a.metadata.id));
        fs::write(&temp, "busy").unwrap();
        let ending = match command {
            "switch" => format!("/switch {}\n/sessions\n/exit\n", b.metadata.id),
            "new" => "/new C\n/sessions\n/exit\n".into(),
            "eof" => String::new(),
            other => format!("/{other}\n/sessions\n/exit\n"),
        };
        let input = RepairingInput {
            inner: Cursor::new(
                format!("/switch {}\n问题\n/sessions\n{ending}", a.metadata.id).into_bytes(),
            ),
            temp,
            lines: 0,
        };
        let mut output = Vec::new();
        run_chat(input, &mut output, Agent::new(ContextModel, 2), dir.store()).unwrap();
        let output = String::from_utf8(output).unwrap();
        assert_eq!(output.matches("自动保存失败").count(), 1, "{command}");
        assert!(!output.contains("命令失败"), "{command}: {output}");
        assert_eq!(
            output.matches("当前会话有未保存内容。").count(),
            1,
            "{command}"
        );
        let history = dir.store().load(&a.metadata.id).unwrap().history;
        assert_eq!(history.len(), 2, "{command}");
        assert!(matches!(&history[0], HistoryEntry::Message(message) if message.content == "问题"));
    }
}

#[test]
fn model_error_keeps_the_last_complete_turn_on_disk() {
    let dir = TestDir::new();
    let mut output = Vec::new();
    let error = run_chat(
        "第一问\n第二问\n".as_bytes(),
        &mut output,
        Agent::new(FakeLlm::new(vec![ModelReply::Text("完整回答".into())]), 2),
        dir.store(),
    )
    .unwrap_err();
    assert_eq!(error, "没有消息");
    let sessions = dir.store().list().unwrap();
    assert_eq!(sessions.len(), 1);
    let history = dir.store().load(&sessions[0].id).unwrap().history;
    assert_eq!(history.len(), 2);
    assert!(matches!(&history[0], HistoryEntry::Message(message) if message.content == "第一问"));
    assert!(
        matches!(&history[1], HistoryEntry::ModelReply(turn) if turn.final_text() == Some("完整回答"))
    );
}

#[test]
fn tool_batch_results_are_auto_saved_as_a_complete_turn_at_eof() {
    let dir = TestDir::new();
    let replies = vec![
        ModelReply::ToolCalls(vec![
            ToolCall {
                id: "ok".into(),
                name: "create_directory".into(),
                args: serde_json::json!({"path":"demo"}),
            },
            ToolCall {
                id: "failed".into(),
                name: "unknown".into(),
                args: serde_json::json!({"path":"x"}),
            },
        ]),
        ModelReply::Text("目录创建成功，另一个工具不可用".into()),
    ];
    let mut output = Vec::new();
    run_chat(
        "建目录\n".as_bytes(),
        &mut output,
        Agent::new(FakeLlm::new(replies), 2),
        dir.store(),
    )
    .unwrap();
    let sessions = dir.store().list().unwrap();
    let history = dir.store().load(&sessions[0].id).unwrap().history;
    assert_eq!(history.len(), 5);
    assert!(
        matches!(&history[2], HistoryEntry::ToolResult(result) if result.call_id == "ok" && result.outcome == Ok(serde_json::json!({"path":"demo","created":true})))
    );
    assert!(
        matches!(&history[3], HistoryEntry::ToolResult(result) if result.call_id == "failed" && result.outcome == Err("未知工具".into()))
    );
    let output = String::from_utf8(output).unwrap();
    assert!(output.contains("[工具结果] {"));
    assert!(output.contains(r#""created":true"#));
    assert!(output.contains("[工具失败] 未知工具"));
    assert!(!output.contains("自动保存失败"));
}
