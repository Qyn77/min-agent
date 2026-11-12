use rust_mini_agent::{
    agent::Agent,
    llm::{FakeLlm, LanguageModel},
    message::{HistoryEntry, Message, ModelReply, Role, ToolCall},
    session,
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

fn completed_history() -> Vec<HistoryEntry> {
    let mut agent = Agent::new(
        FakeLlm::new(vec![
            ModelReply::ToolCalls(vec![
                ToolCall {
                    id: "a".into(),
                    name: "add".into(),
                    args: vec![12, 8],
                },
                ToolCall {
                    id: "b".into(),
                    name: "subtract".into(),
                    args: vec![30, 7],
                },
                ToolCall {
                    id: "c".into(),
                    name: "unknown".into(),
                    args: vec![1, 2],
                },
            ]),
            ModelReply::Text("成功 20、23，另一个工具不可用".into()),
        ]),
        2,
    );
    agent.run("三个工具".into()).unwrap();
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
        matches!(&loaded[2], HistoryEntry::ToolResult(result) if result.call_id == "a" && result.outcome == Ok(20))
    );
    assert!(
        matches!(&loaded[3], HistoryEntry::ToolResult(result) if result.call_id == "b" && result.outcome == Ok(23))
    );
    assert!(
        matches!(&loaded[4], HistoryEntry::ToolResult(result) if result.call_id == "c" && result.outcome == Err("未知工具".into()))
    );
    let file: serde_json::Value = serde_json::from_slice(&fs::read(dir.file()).unwrap()).unwrap();
    assert_eq!(file["version"], 1);
    assert_eq!(file.as_object().unwrap().len(), 2);
    assert!(file.get("history").is_some());
}

struct RestoredModel;
impl LanguageModel for RestoredModel {
    fn chat(&mut self, history: &[HistoryEntry]) -> Result<ModelReply, String> {
        assert_eq!(history.len(), 7);
        assert!(
            matches!(&history[0], HistoryEntry::Message(message) if message.content == "三个工具")
        );
        assert!(
            matches!(&history[2], HistoryEntry::ToolResult(result) if result.outcome == Ok(20))
        );
        assert!(matches!(&history[6], HistoryEntry::Message(message) if message.content == "继续"));
        Ok(ModelReply::Text("已读取恢复的上下文".into()))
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
    if let HistoryEntry::ModelReply(ModelReply::ToolCalls(calls)) = &mut duplicate[1] {
        calls[1].id = calls[0].id.clone();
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
            outcome: Ok(1),
        },
    ));
    let mut empty_batch = completed_history();
    empty_batch[1] = HistoryEntry::ModelReply(ModelReply::ToolCalls(vec![]));
    let mut bad_args = completed_history();
    if let HistoryEntry::ModelReply(ModelReply::ToolCalls(calls)) = &mut bad_args[1] {
        calls[0].args.clear();
    }
    for history in [
        no_answer,
        extra_result,
        empty_batch,
        bad_args,
        vec![HistoryEntry::ModelReply(ModelReply::Text(
            "无用户消息".into(),
        ))],
        vec![
            user("问题"),
            HistoryEntry::ModelReply(ModelReply::Text(" ".into())),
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
