use rust_mini_agent::agent::Agent;
use rust_mini_agent::llm::LanguageModel;
use rust_mini_agent::message::{AssistantTurn, HistoryEntry, ModelReply, ToolCall};

// 第二种模型实现：检查收到的历史，并根据实际工具结果生成回答。
struct HistoryCheckingModel {
    calls: usize,
    workspace: std::path::PathBuf,
}

impl LanguageModel for HistoryCheckingModel {
    fn chat(&mut self, history: &[HistoryEntry]) -> Result<AssistantTurn, String> {
        self.calls += 1;
        match self.calls {
            1 => {
                assert_eq!(history.len(), 1);
                assert!(matches!(&history[0], HistoryEntry::Message(message)
                    if message.content == "在 demo 目录写文件"));
                Ok(ModelReply::ToolCalls(vec![
                    ToolCall {
                        id: "dir_call".into(),
                        name: "create_directory".into(),
                        args: serde_json::json!({"path":"demo"}),
                    },
                    ToolCall {
                        id: "write_call".into(),
                        name: "write_file".into(),
                        args: serde_json::json!({"path":"demo/a.txt","content":"hello"}),
                    },
                ])
                .into())
            }
            2 => {
                assert_eq!(history.len(), 4);
                assert!(matches!(&history[1], HistoryEntry::ModelReply(turn)
                    if turn.tool_calls.len() == 2 && turn.tool_calls[0].id == "dir_call"));
                match (&history[2], &history[3]) {
                    (HistoryEntry::ToolResult(dir), HistoryEntry::ToolResult(write)) => {
                        assert_eq!(dir.call_id, "dir_call");
                        assert_eq!(write.call_id, "write_call");
                        assert_eq!(dir.outcome.as_ref().unwrap()["created"], true);
                        assert_eq!(write.outcome.as_ref().unwrap()["bytes_written"], 5);
                        Ok(ModelReply::Text("目录和文件都建好了".into()).into())
                    }
                    _ => Err("未收到工具结果".into()),
                }
            }
            3 => {
                assert_eq!(history.len(), 6);
                assert!(matches!(&history[4], HistoryEntry::ModelReply(turn)
                    if turn.final_text() == Some("目录和文件都建好了")));
                assert!(matches!(&history[5], HistoryEntry::Message(message)
                    if message.content == "上一轮结果是什么？"));
                assert_eq!(
                    std::fs::read_to_string(self.workspace.join("demo/a.txt")).unwrap(),
                    "hello"
                );
                match &history[2] {
                    HistoryEntry::ToolResult(result) => {
                        assert_eq!(result.call_id, "dir_call");
                        Ok(ModelReply::Text("上一轮创建了 demo，文件内容是 hello".into()).into())
                    }
                    _ => Err("上一轮工具结果丢失".into()),
                }
            }
            _ => Err("不应继续调用模型".into()),
        }
    }
}

fn workspace() -> std::path::PathBuf {
    let path = std::env::temp_dir().join(format!(
        "rust-mini-agent-interface-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&path).unwrap();
    path
}

#[test]
fn agent_accepts_another_model_and_passes_updated_history() {
    let workspace = workspace();
    let mut agent = Agent::with_tools(
        HistoryCheckingModel {
            calls: 0,
            workspace: workspace.clone(),
        },
        3,
        rust_mini_agent::tools::ToolExecutor::new(&workspace),
    );
    assert_eq!(
        agent.run("在 demo 目录写文件".into()),
        Ok("目录和文件都建好了".into())
    );
    assert_eq!(agent.history().len(), 5);
    let _ = std::fs::remove_dir_all(workspace);
}

#[test]
fn consecutive_runs_preserve_user_messages_tool_results_and_answers() {
    let workspace = workspace();
    let mut agent = Agent::with_tools(
        HistoryCheckingModel {
            calls: 0,
            workspace: workspace.clone(),
        },
        3,
        rust_mini_agent::tools::ToolExecutor::new(&workspace),
    );
    assert_eq!(
        agent.run("在 demo 目录写文件".into()),
        Ok("目录和文件都建好了".into())
    );
    assert_eq!(
        agent.run("上一轮结果是什么？".into()),
        Ok("上一轮创建了 demo，文件内容是 hello".into())
    );
    assert_eq!(agent.history().len(), 7);
    let _ = std::fs::remove_dir_all(workspace);
}
