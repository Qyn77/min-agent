//! 完整会话的本地保存与恢复；不保存模型配置或密钥。

use crate::{
    message::{HistoryEntry, Role},
    tools::validate_calls,
};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::Path,
};

mod store;
pub use store::{SessionMetadata, SessionStore, StoredSession};

pub const DEFAULT_PATH: &str = ".sessions/current.json";
const VERSION: u32 = 4;

#[derive(Serialize)]
struct SavedSession<'a> {
    version: u32,
    history: &'a [HistoryEntry],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LoadedSession {
    version: u32,
    history: Vec<HistoryEntry>,
}

pub fn save(path: impl AsRef<Path>, history: &[HistoryEntry]) -> Result<(), String> {
    validate_history(history)?;
    let bytes = serde_json::to_vec_pretty(&SavedSession {
        version: VERSION,
        history,
    })
    .map_err(|_| "会话序列化失败")?;
    write_archive(path.as_ref(), &bytes, true)
}

fn write_archive(path: &Path, bytes: &[u8], overwrite: bool) -> Result<(), String> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent).map_err(|_| "无法创建会话目录")?;
    }
    // 同目录临时文件 + rename：写入失败时不覆盖已有存档。
    let temporary = path.with_extension("json.tmp");
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)
        .map_err(|_| "无法创建会话临时文件，可能有其他保存操作或遗留临时文件")?;
    let result = (|| {
        file.write_all(bytes).map_err(|_| "会话文件写入失败")?;
        file.sync_all().map_err(|_| "会话文件同步失败")?;
        drop(file);
        if overwrite {
            fs::rename(&temporary, path).map_err(|_| "无法替换会话存档")?;
        } else {
            // 新会话通过硬链接发布完整文件，目标已存在时失败，绝不覆盖。
            fs::hard_link(&temporary, path).map_err(|_| "无法创建会话存档，文件可能已存在")?;
            let _ = fs::remove_file(&temporary);
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

pub fn load(path: impl AsRef<Path>) -> Result<Vec<HistoryEntry>, String> {
    let bytes = fs::read(path).map_err(|_| "无法读取会话存档，请先 /save 或检查文件权限")?;
    let saved: LoadedSession =
        serde_json::from_slice(&bytes).map_err(|_| "会话存档 JSON 格式无效")?;
    // 版本 1、3 的旧历史由 AssistantTurn 的兼容反序列化自动迁移。
    if !matches!(saved.version, 1 | 3 | VERSION) {
        return Err("会话存档版本不支持".into());
    }
    validate_history(&saved.history)?;
    Ok(saved.history)
}

/// 只接受完整轮次，避免将缺少工具结果等不完整历史交给真实 API。
pub fn validate_history(history: &[HistoryEntry]) -> Result<(), String> {
    let mut index = 0;
    while index < history.len() {
        match &history[index] {
            HistoryEntry::Message(message) if matches!(message.role, Role::User) => index += 1,
            _ => return Err("会话轮次必须从用户消息开始".into()),
        }
        loop {
            match history.get(index) {
                Some(HistoryEntry::ModelReply(turn)) if !turn.tool_calls.is_empty() => {
                    let calls = &turn.tool_calls;
                    validate_calls(calls)?;
                    index += 1;
                    for call in calls {
                        if !call.args.is_object() {
                            return Err("存档工具参数必须是 JSON 对象".into());
                        }
                        match history.get(index) {
                            Some(HistoryEntry::ToolResult(result)) if result.call_id == call.id => {
                                index += 1
                            }
                            _ => return Err("存档工具结果缺失、顺序错误或 ID 不匹配".into()),
                        }
                    }
                }
                Some(HistoryEntry::ModelReply(turn)) if turn.final_text().is_some() => {
                    index += 1;
                    break;
                }
                _ => return Err("会话缺少最终回答或消息顺序无效".into()),
            }
        }
    }
    Ok(())
}
