//! 终端输入输出与会话选择；可用假模型和内存输入输出进行验收。

use crate::{agent::Agent, events::AgentEvent, llm::LanguageModel, session::SessionStore};
use std::io::{BufRead, Write};

/// 返回 I/O 或模型错误；本地命令失败时打印原因，继续当前会话。
pub fn run_chat<M: LanguageModel>(
    mut input: impl BufRead,
    mut output: impl Write,
    mut agent: Agent<M>,
    store: SessionStore,
) -> Result<(), String> {
    // 入口接收新 Agent，避免把已有历史误当作已保存的空会话。
    if !agent.history().is_empty() {
        return Err("终端入口需要没有历史的新 Agent".into());
    }
    let mut current = store.create("新会话")?.metadata;
    let mut dirty = false;
    let io_error = |error: std::io::Error| error.to_string();
    writeln!(output, "DeepSeek 终端聊天：/new 名称，/sessions 列表，/switch ID，/save 保存，/load 导入旧存档，/clear 新会话，/exit 退出。\n当前会话：{}（{}）", current.name, current.id).map_err(io_error)?;
    loop {
        write!(output, "你：").map_err(io_error)?;
        output.flush().map_err(io_error)?;
        let mut line = String::new();
        if input.read_line(&mut line).map_err(io_error)? == 0 {
            if dirty {
                writeln!(
                    output,
                    "输入已结束：当前会话有未保存内容，磁盘上保留的是上次保存的历史。"
                )
                .map_err(io_error)?;
            }
            break;
        }
        let text = line.trim();
        if text.is_empty() {
            continue;
        }
        if text.starts_with('/') {
            let (command, argument) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
            let argument = argument.trim();
            let result: Result<String, String> = (|| {
                match command {
                    "/new" | "/clear" | "/switch" | "/load" | "/exit" if dirty => {
                        return Err("当前会话有未保存内容，请先 /save，再切换或退出".into());
                    }
                    _ => {}
                }
                match command {
                    "/save" if argument.is_empty() => {
                        current = store.save(&current.id, agent.history())?;
                        dirty = false;
                        Ok(format!("已保存：{}（{}）", current.name, current.id))
                    }
                    "/sessions" if argument.is_empty() => {
                        let mut lines = vec!["会话列表（* 为当前会话，时间为 Unix 秒）：".to_string()];
                        for metadata in store.list()? {
                            lines.push(format!("{} {} | {} | 更新 {}", if metadata.id == current.id { "*" } else { " " }, metadata.id, metadata.name, metadata.updated_at));
                        }
                        if dirty { lines.push("当前会话有未保存内容。".into()); }
                        Ok(lines.join("\n"))
                    }
                    "/new" if !argument.is_empty() => {
                        let created = store.create(argument)?;
                        agent.restore_history(created.history)?;
                        current = created.metadata;
                        Ok(format!("已开始新会话：{}（{}）", current.name, current.id))
                    }
                    "/clear" if argument.is_empty() => {
                        let created = store.create("新会话")?;
                        agent.restore_history(created.history)?;
                        current = created.metadata;
                        Ok(format!("已开始新会话：{}（{}）", current.name, current.id))
                    }
                    "/switch" if !argument.is_empty() => {
                        let restored = store.load(argument)?;
                        agent.restore_history(restored.history)?;
                        current = restored.metadata;
                        Ok(format!("已切换会话：{}（{}），{} 条记录", current.name, current.id, agent.history().len()))
                    }
                    "/load" if argument.is_empty() => {
                        let imported = store.import_current()?;
                        agent.restore_history(imported.history)?;
                        current = imported.metadata;
                        Ok(format!("已导入并切换：{}（{}）", current.name, current.id))
                    }
                    "/exit" if argument.is_empty() => Ok(String::new()),
                    _ => Err("未知命令或参数错误。用法：/new 名称、/sessions、/switch ID、/save、/load、/clear、/exit".into()),
                }
            })();
            match result {
                Ok(_) if command == "/exit" => break,
                Ok(message) => writeln!(output, "{message}").map_err(io_error)?,
                Err(error) => {
                    writeln!(output, "命令失败，当前会话未切换：{error}").map_err(io_error)?
                }
            }
            continue;
        }

        let mut event_output = Ok(());
        let answer = agent.run_with_events(text.to_string(), |event| {
            if event_output.is_err() {
                return;
            }
            event_output = match event {
                AgentEvent::ToolStarted(call) => writeln!(
                    output,
                    "[调用工具] {} {:?}（ID：{}）",
                    call.name, call.args, call.id
                ),
                AgentEvent::ToolFinished(result) => match &result.outcome {
                    Ok(value) => writeln!(output, "[工具结果] {value}（ID：{}）", result.call_id),
                    Err(error) => writeln!(output, "[工具失败] {error}（ID：{}）", result.call_id),
                },
            };
        });
        event_output.map_err(io_error)?;
        let answer = answer?;
        dirty = true;
        writeln!(output, "助手：{answer}").map_err(io_error)?;
    }
    Ok(())
}
