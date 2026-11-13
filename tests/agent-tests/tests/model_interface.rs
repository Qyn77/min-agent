use rust_mini_agent::agent::Agent;
use rust_mini_agent::llm::LanguageModel;
use rust_mini_agent::message::{HistoryEntry, ModelReply, ToolCall};

// 第二种模型实现：检查收到的历史，并根据实际工具结果生成回答。
struct HistoryCheckingModel {
    calls: usize,
}

impl LanguageModel for HistoryCheckingModel {
    fn chat(&mut self, history: &[HistoryEntry]) -> Result<ModelReply, String> {
        self.calls += 1;
        match self.calls {
            1 => {
                assert_eq!(history.len(), 1);
                assert!(matches!(&history[0], HistoryEntry::Message(message)
                    if message.content == "计算 4 + 5"));
                Ok(ModelReply::ToolCalls(vec![ToolCall {
                    id: "interface_call".into(),
                    name: "add".into(),
                    args: serde_json::json!({"a":4,"b":5}),
                }]))
            }
            2 => {
                assert_eq!(history.len(), 3);
                assert!(
                    matches!(&history[1], HistoryEntry::ModelReply(ModelReply::ToolCalls(calls))
                    if calls.len() == 1 && calls[0].id == "interface_call")
                );
                match &history[2] {
                    HistoryEntry::ToolResult(result) => {
                        assert_eq!(result.call_id, "interface_call");
                        let value = result.outcome.as_ref().map_err(|error| error.clone())?;
                        Ok(ModelReply::Text(format!("工具算得 {value}")))
                    }
                    _ => Err("未收到工具结果".into()),
                }
            }
            3 => {
                assert_eq!(history.len(), 5);
                assert!(
                    matches!(&history[3], HistoryEntry::ModelReply(ModelReply::Text(text))
                    if text == "工具算得 9")
                );
                assert!(matches!(&history[4], HistoryEntry::Message(message)
                    if message.content == "上一轮结果是什么？"));
                match &history[2] {
                    HistoryEntry::ToolResult(result) => {
                        assert_eq!(result.call_id, "interface_call");
                        let value = result.outcome.as_ref().map_err(|error| error.clone())?;
                        Ok(ModelReply::Text(format!("上一轮结果是 {value}")))
                    }
                    _ => Err("上一轮工具结果丢失".into()),
                }
            }
            _ => Err("不应继续调用模型".into()),
        }
    }
}

#[test]
fn agent_accepts_another_model_and_passes_updated_history() {
    let mut agent = Agent::new(HistoryCheckingModel { calls: 0 }, 3);
    assert_eq!(agent.run("计算 4 + 5".into()), Ok("工具算得 9".into()));
    assert_eq!(agent.history().len(), 4);
}

#[test]
fn consecutive_runs_preserve_user_messages_tool_results_and_answers() {
    let mut agent = Agent::new(HistoryCheckingModel { calls: 0 }, 3);
    assert_eq!(agent.run("计算 4 + 5".into()), Ok("工具算得 9".into()));
    assert_eq!(
        agent.run("上一轮结果是什么？".into()),
        Ok("上一轮结果是 9".into())
    );
    assert_eq!(agent.history().len(), 6);
}
