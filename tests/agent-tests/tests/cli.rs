use rust_mini_agent::{
    agent::Agent,
    cli::run_chat,
    llm::{FakeLlm, LanguageModel},
    message::{HistoryEntry, Message, ModelReply, Role},
    session::{self, SessionStore},
};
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
    fn chat(&mut self, history: &[HistoryEntry]) -> Result<ModelReply, String> {
        let questions: Vec<_> = history
            .iter()
            .filter_map(|entry| match entry {
                HistoryEntry::Message(message) if matches!(message.role, Role::User) => {
                    Some(message.content.as_str())
                }
                _ => None,
            })
            .collect();
        Ok(ModelReply::Text(questions.join("、")))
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
            "/switch {}\n苹果\n/save\n/switch {}\n香蕉\n/save\n/switch {}\n继续\n/save\n/sessions\n/exit\n",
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
    let restarted = chat(
        &dir,
        &format!("/switch {}\n重启\n/save\n/exit\n", a.metadata.id),
    );
    assert!(restarted.contains("助手：苹果、继续、重启"));
}

#[test]
fn dirty_history_blocks_switch_new_clear_load_and_exit_until_saved() {
    let dir = TestDir::new();
    let output = chat(
        &dir,
        "问题\n/new B\n/switch missing\n/clear\n/load\n/exit\n继续\n/save\n/new B\n新问题\n/save\n/exit\n",
    );
    assert_eq!(output.matches("请先 /save").count(), 5);
    assert!(output.contains("助手：问题、继续"));
    assert!(output.contains("助手：新问题\n"));
    let sessions = dir.store().list().unwrap();
    assert_eq!(sessions.len(), 2);
    assert!(sessions.iter().any(|item| item.name == "B"));
}

#[test]
fn failed_save_keeps_dirty_history_and_does_not_switch() {
    let dir = TestDir::new();
    let a = dir.store().create("A").unwrap();
    let path = dir.0.join(format!("{}.json", a.metadata.id));
    let before = fs::read(&path).unwrap();
    let temp = path.with_extension("json.tmp");
    fs::write(&temp, "keep").unwrap();
    let output = chat(
        &dir,
        &format!("/switch {}\n问题\n/save\n/new B\n", a.metadata.id),
    );
    assert!(output.contains("无法创建会话临时文件"));
    assert!(output.contains("请先 /save"));
    assert!(output.contains("当前会话有未保存内容，磁盘上保留的是上次保存的历史"));
    assert_eq!(fs::read(path).unwrap(), before);
    assert_eq!(fs::read_to_string(temp).unwrap(), "keep");
    assert!(
        !dir.store()
            .list()
            .unwrap()
            .iter()
            .any(|item| item.name == "B")
    );
}

#[test]
fn invalid_commands_and_failed_switch_do_not_reach_the_model() {
    let dir = TestDir::new();
    let mut output = Vec::new();
    // 无预设回复：若命令意外交给模型，此入口就会失败。
    run_chat("/new\n/switch\n/switch missing\n/switch ../outside\n/save extra\n/unknown\n/sessions\n/clear\n/exit\n".as_bytes(), &mut output, Agent::new(FakeLlm::new(vec![]), 2), dir.store()).unwrap();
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
        HistoryEntry::ModelReply(ModelReply::Text("旧回答".into())),
    ];
    let path = dir.0.join("current.json");
    session::save(&path, &history).unwrap();
    let before = fs::read(&path).unwrap();
    let output = chat(&dir, "/load\n新问题\n/save\n/exit\n");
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
