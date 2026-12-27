use rust_mini_agent::{
    agent::Agent,
    llm::{FakeLlm, LanguageModel},
    message::{AssistantTurn, HistoryEntry, Message, ModelReply, Role, ToolCall},
    session,
    tools::ToolExecutor,
};
use serde_json::json;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT_ID: AtomicU64 = AtomicU64::new(0);
struct TestDir(PathBuf);
impl TestDir {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "rust-mini-agent-session-{}-{}",
            std::process::id(),
            NEXT_ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn file(&self) -> PathBuf {
        self.0.join("nested/session.json")
    }
}
impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn user(text: &str) -> HistoryEntry {
    HistoryEntry::Message(Message {
        role: Role::User,
        content: text.into(),
    })
}

fn session_workspace() -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "rust-mini-agent-session-ws-{}-{}",
        std::process::id(),
        NEXT_ID.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&path).unwrap();
    path
}

fn completed_history() -> Vec<HistoryEntry> {
    let workspace = session_workspace();
    let mut agent = Agent::with_tools(
        FakeLlm::new(vec![
            ModelReply::ToolCalls(vec![
                ToolCall {
                    id: "a".into(),
                    name: "create_directory".into(),
                    args: serde_json::json!({"path":"notes"}),
                },
                ToolCall {
                    id: "b".into(),
                    name: "write_file".into(),
                    args: serde_json::json!({"path":"notes/a.txt","content":"hello"}),
                },
                ToolCall {
                    id: "c".into(),
                    name: "unknown".into(),
                    args: serde_json::json!({"path":"x"}),
                },
            ]),
            ModelReply::Text("成功 20、23，另一个工具不可用".into()),
        ]),
        2,
        ToolExecutor::new(&workspace),
    );
    agent.run("三个工具".into()).unwrap();
    let _ = fs::remove_dir_all(&workspace);
    // 通过序列化移动出等价历史，测试无需访问 Agent 私有字段。
    serde_json::from_value(serde_json::to_value(agent.history()).unwrap()).unwrap()
}

#[test]
fn file_round_trip_preserves_multi_tool_results_and_errors() {
    let dir = TestDir::new();
    let history = completed_history();
    session::save(dir.file(), &history).unwrap();
    let loaded = session::load(dir.file()).unwrap();
    assert_eq!(
        serde_json::to_value(&history).unwrap(),
        serde_json::to_value(&loaded).unwrap()
    );
    assert!(
        matches!(&loaded[2], HistoryEntry::ToolResult(result) if result.call_id == "a" && result.outcome == Ok(serde_json::json!({"path":"notes","created":true})))
    );
    assert!(
        matches!(&loaded[3], HistoryEntry::ToolResult(result) if result.call_id == "b" && result.outcome == Ok(serde_json::json!({"path":"notes/a.txt","bytes_written":5})))
    );
    assert!(
        matches!(&loaded[4], HistoryEntry::ToolResult(result) if result.call_id == "c" && result.outcome == Err("未知工具".into()))
    );
    let file: serde_json::Value = serde_json::from_slice(&fs::read(dir.file()).unwrap()).unwrap();
    assert_eq!(file["version"], 4);
    assert_eq!(file.as_object().unwrap().len(), 2);
    assert!(file.get("history").is_some());
}

struct RestoredModel;
impl LanguageModel for RestoredModel {
    fn chat(&mut self, history: &[HistoryEntry]) -> Result<AssistantTurn, String> {
        assert_eq!(history.len(), 7);
        assert!(
            matches!(&history[0], HistoryEntry::Message(message) if message.content == "三个工具")
        );
        assert!(
            matches!(&history[2], HistoryEntry::ToolResult(result) if result.outcome == Ok(serde_json::json!({"path":"notes","created":true})))
        );
        assert!(matches!(&history[6], HistoryEntry::Message(message) if message.content == "继续"));
        Ok(ModelReply::Text("已读取恢复的上下文".into()).into())
    }
}

#[test]
fn new_agent_can_continue_from_loaded_history() {
    let dir = TestDir::new();
    session::save(dir.file(), &completed_history()).unwrap();
    let mut agent = Agent::new(RestoredModel, 2);
    agent
        .restore_history(session::load(dir.file()).unwrap())
        .unwrap();
    assert_eq!(agent.run("继续".into()), Ok("已读取恢复的上下文".into()));
    assert_eq!(agent.history().len(), 8);
}

#[test]
fn empty_session_can_be_saved_and_can_replace_existing_archive() {
    let dir = TestDir::new();
    session::save(dir.file(), &completed_history()).unwrap();
    session::save(dir.file(), &[]).unwrap();
    assert!(session::load(dir.file()).unwrap().is_empty());
    assert!(!dir.file().with_extension("json.tmp").exists());
}

#[test]
fn incomplete_save_does_not_overwrite_existing_archive() {
    let dir = TestDir::new();
    session::save(dir.file(), &completed_history()).unwrap();
    let before = fs::read(dir.file()).unwrap();
    assert!(session::save(dir.file(), &[user("未回答")]).is_err());
    assert_eq!(fs::read(dir.file()).unwrap(), before);
}

#[test]
fn invalid_restore_preserves_current_agent_history() {
    let mut agent = Agent::new(FakeLlm::new(vec![ModelReply::Text("原来的回答".into())]), 1);
    agent.run("原来的问题".into()).unwrap();
    let before = serde_json::to_value(agent.history()).unwrap();
    assert!(agent.restore_history(vec![user("不完整")]).is_err());
    assert_eq!(serde_json::to_value(agent.history()).unwrap(), before);
}

#[test]
fn malformed_missing_and_unsupported_archives_are_errors() {
    let dir = TestDir::new();
    assert!(session::load(dir.file()).is_err());
    fs::create_dir_all(dir.file().parent().unwrap()).unwrap();
    for value in [
        "not json".to_string(),
        json!({"version":999,"history":[]}).to_string(),
        json!({"version":1,"history":[{"Unexpected":{}}]}).to_string(),
    ] {
        fs::write(dir.file(), value).unwrap();
        assert!(session::load(dir.file()).is_err());
    }
}

#[test]
fn mismatched_missing_duplicate_or_out_of_order_results_are_rejected() {
    let mut wrong_id = completed_history();
    if let HistoryEntry::ToolResult(result) = &mut wrong_id[2] {
        result.call_id = "wrong".into();
    }
    let mut missing = completed_history();
    missing.remove(3);
    let mut wrong_order = completed_history();
    wrong_order.swap(2, 3);
    let mut duplicate = completed_history();
    if let HistoryEntry::ModelReply(turn) = &mut duplicate[1] {
        turn.tool_calls[1].id = turn.tool_calls[0].id.clone();
    }
    for history in [wrong_id, missing, wrong_order, duplicate] {
        let dir = TestDir::new();
        // 手工写入无效文件，证明 load 的语义检查也生效。
        fs::create_dir_all(dir.file().parent().unwrap()).unwrap();
        fs::write(
            dir.file(),
            json!({"version":1,"history":history}).to_string(),
        )
        .unwrap();
        assert!(session::load(dir.file()).is_err());
    }
}

#[test]
fn incomplete_or_unexpected_message_sequences_are_rejected() {
    let mut no_answer = completed_history();
    no_answer.pop();
    let mut extra_result = completed_history();
    extra_result.push(HistoryEntry::ToolResult(
        rust_mini_agent::message::ToolResult {
            call_id: "extra".into(),
            outcome: Ok(serde_json::json!(1)),
        },
    ));
    let mut empty_batch = completed_history();
    empty_batch[1] = HistoryEntry::model_reply(ModelReply::ToolCalls(vec![]));
    let mut bad_args = completed_history();
    if let HistoryEntry::ModelReply(turn) = &mut bad_args[1] {
        turn.tool_calls[0].args = serde_json::json!([]);
    }
    for history in [
        no_answer,
        extra_result,
        empty_batch,
        bad_args,
        vec![HistoryEntry::model_reply(ModelReply::Text(
            "无用户消息".into(),
        ))],
        vec![
            user("问题"),
            HistoryEntry::model_reply(ModelReply::Text(" ".into())),
        ],
    ] {
        assert!(session::validate_history(&history).is_err());
    }
}

#[test]
fn busy_temporary_file_does_not_damage_archive_or_foreign_temporary_file() {
    let dir = TestDir::new();
    session::save(dir.file(), &completed_history()).unwrap();
    let before = fs::read(dir.file()).unwrap();
    let temp = dir.file().with_extension("json.tmp");
    fs::write(&temp, "existing temporary data").unwrap();
    assert!(session::save(dir.file(), &[]).is_err());
    assert_eq!(fs::read(dir.file()).unwrap(), before);
    assert_eq!(fs::read_to_string(temp).unwrap(), "existing temporary data");
}

#[test]
fn save_reports_invalid_parent_directory() {
    let dir = TestDir::new();
    let file = dir.0.join("not-a-directory");
    fs::write(&file, "keep").unwrap();
    assert!(session::save(Path::new(&file).join("session.json"), &[]).is_err());
    assert_eq!(fs::read_to_string(file).unwrap(), "keep");
}

#[test]
fn named_sessions_are_independent_and_survive_a_new_store_instance() {
    let dir = TestDir::new();
    let store = session::SessionStore::new(&dir.0);
    let a = store.create("  Rust 学习  ").unwrap();
    let b = store.create("Rust 学习").unwrap();
    assert_ne!(a.metadata.id, b.metadata.id);
    assert_eq!(a.metadata.name, "Rust 学习");
    let metadata = store.save(&a.metadata.id, &completed_history()).unwrap();
    assert_eq!(metadata.created_at, a.metadata.created_at);
    assert!(metadata.updated_at >= a.metadata.updated_at);
    let reopened = session::SessionStore::new(&dir.0);
    let restored = reopened.load(&a.metadata.id).unwrap();
    assert_eq!(
        serde_json::to_value(restored.history).unwrap(),
        serde_json::to_value(completed_history()).unwrap()
    );
    assert!(reopened.load(&b.metadata.id).unwrap().history.is_empty());
    let mut agent = Agent::new(RestoredModel, 2);
    agent
        .restore_history(reopened.load(&a.metadata.id).unwrap().history)
        .unwrap();
    assert_eq!(agent.run("继续".into()).unwrap(), "已读取恢复的上下文");
}

#[test]
fn legacy_import_preserves_the_original_and_rejects_invalid_history() {
    let dir = TestDir::new();
    session::save(dir.file(), &completed_history()).unwrap();
    let before = fs::read(dir.file()).unwrap();
    let store = session::SessionStore::new(dir.0.join("sessions"));
    let imported = store.import_legacy(dir.file(), "旧对话").unwrap();
    assert_eq!(fs::read(dir.file()).unwrap(), before);
    assert_eq!(
        serde_json::to_value(store.load(&imported.metadata.id).unwrap().history).unwrap(),
        serde_json::to_value(completed_history()).unwrap()
    );
    fs::write(
        dir.file(),
        json!({"version":1,"history":[user("未回答")]}).to_string(),
    )
    .unwrap();
    assert!(store.import_legacy(dir.file(), "无效").is_err());
    assert_eq!(fs::read_dir(dir.0.join("sessions")).unwrap().count(), 1);
}

#[test]
fn invalid_ids_and_names_do_not_create_or_access_archives() {
    let dir = TestDir::new();
    let root = dir.0.join("sessions");
    let store = session::SessionStore::new(&root);
    assert!(store.create("  ").is_err());
    for id in ["", "../outside", "/absolute", "a/b", "a\\b", ".", ".."] {
        assert!(store.load(id).is_err());
        assert!(store.save(id, &[]).is_err());
    }
    assert!(!root.exists());
    assert!(store.load("missing").is_err());
    assert!(store.save("missing", &[]).is_err());
}

#[test]
fn invalid_named_save_or_busy_temp_preserves_existing_archive() {
    let dir = TestDir::new();
    let store = session::SessionStore::new(&dir.0);
    let session = store.create("会话 A").unwrap();
    let path = dir.0.join(format!("{}.json", session.metadata.id));
    let before = fs::read(&path).unwrap();
    assert!(store.save(&session.metadata.id, &[user("未回答")]).is_err());
    assert_eq!(fs::read(&path).unwrap(), before);
    let temp = path.with_extension("json.tmp");
    fs::write(&temp, "keep").unwrap();
    assert!(
        store
            .save(&session.metadata.id, &completed_history())
            .is_err()
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    assert_eq!(fs::read_to_string(temp).unwrap(), "keep");
}

#[test]
fn named_load_rejects_corrupt_metadata_versions_and_history() {
    let dir = TestDir::new();
    let store = session::SessionStore::new(&dir.0);
    let session = store.create("会话").unwrap();
    let path = dir.0.join(format!("{}.json", session.metadata.id));
    let original: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let mut wrong_id = original.clone();
    wrong_id["metadata"]["id"] = json!("another");
    let mut wrong_name = original.clone();
    wrong_name["metadata"]["name"] = json!(" ");
    let mut wrong_time = original.clone();
    wrong_time["metadata"]["updated_at"] = json!(0);
    let mut wrong_version = original.clone();
    wrong_version["version"] = json!(999);
    let mut unfinished = original.clone();
    unfinished["history"] = json!([user("未回答")]);
    for value in [wrong_id, wrong_name, wrong_time, wrong_version, unfinished] {
        fs::write(&path, value.to_string()).unwrap();
        assert!(store.load(&session.metadata.id).is_err());
    }
    fs::write(path, "not json").unwrap();
    assert!(store.load(&session.metadata.id).is_err());
}

fn legacy_history() -> serde_json::Value {
    json!([
        {"Message":{"role":"User","content":"计算 2 + 3"}},
        {"ModelReply":{"ToolCalls":[
            {"id":"a","name":"add","args":[12,8]},
            {"id":"b","name":"subtract","args":[30,7]}
        ]}},
        {"ToolResult":{"call_id":"a","outcome":{"Ok":20}}},
        {"ToolResult":{"call_id":"b","outcome":{"Ok":23}}},
        {"ModelReply":{"Text":"结果是 20"}}
    ])
}

#[test]
fn legacy_versions_with_integer_arrays_load_and_resave_as_json_objects() {
    let dir = TestDir::new();
    fs::create_dir_all(dir.file().parent().unwrap()).unwrap();
    fs::write(
        dir.file(),
        json!({"version":1,"history":legacy_history()}).to_string(),
    )
    .unwrap();
    let migrated = session::load(dir.file()).unwrap();
    assert!(matches!(&migrated[1], HistoryEntry::ModelReply(turn)
            if turn.tool_calls[0].args == json!({"a":12,"b":8})));
    // 版本 2、3 的多会话也原地兼容，读取不修改源文件，保存时升为版本 4。
    let store = session::SessionStore::new(dir.0.join("sessions"));
    let saved = store.create("旧版").unwrap();
    let path = dir.0.join(format!("sessions/{}.json", saved.metadata.id));
    let mut old: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    old["version"] = json!(2);
    old["history"] = legacy_history();
    fs::write(&path, old.to_string()).unwrap();
    let before = fs::read(&path).unwrap();
    let loaded = store.load(&saved.metadata.id).unwrap();
    assert_eq!(fs::read(&path).unwrap(), before);
    store.save(&saved.metadata.id, &loaded.history).unwrap();
    let updated: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(updated["version"], 4);
    assert_eq!(
        updated["history"][1]["ModelReply"]["tool_calls"][0]["args"],
        json!({"a":12,"b":8})
    );
}

#[test]
fn malformed_legacy_arrays_are_rejected_instead_of_silently_truncated() {
    let dir = TestDir::new();
    fs::create_dir_all(dir.file().parent().unwrap()).unwrap();
    for args in [json!([]), json!([1]), json!([1, 2, 3]), json!([1, "2"])] {
        let mut history = legacy_history();
        history[1]["ModelReply"]["ToolCalls"][0]["args"] = args;
        fs::write(
            dir.file(),
            json!({"version":1,"history":history}).to_string(),
        )
        .unwrap();
        assert!(session::load(dir.file()).is_err());
    }
}
