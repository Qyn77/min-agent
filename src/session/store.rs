//! 按 ID 创建、列出、保存和读取独立会话。

use super::{validate_history, write_archive};
use crate::message::HistoryEntry;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

const VERSION: u32 = 4;
static NEXT_ID: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionMetadata {
    pub id: String,
    pub name: String,
    /// Unix 时间戳，单位为秒。
    pub created_at: u64,
    pub updated_at: u64,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoredSession {
    version: u32,
    pub metadata: SessionMetadata,
    pub history: Vec<HistoryEntry>,
}

pub struct SessionStore {
    directory: PathBuf,
}

impl SessionStore {
    pub fn new(directory: impl AsRef<Path>) -> Self {
        Self {
            directory: directory.as_ref().to_path_buf(),
        }
    }

    pub fn create(&self, name: &str) -> Result<StoredSession, String> {
        self.create_with_history(name, Vec::new())
    }

    pub fn list(&self) -> Result<Vec<SessionMetadata>, String> {
        let entries = match fs::read_dir(&self.directory) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(_) => return Err("无法读取会话目录".into()),
        };
        let mut sessions = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|_| "无法读取会话目录条目")?;
            if !entry
                .file_type()
                .map_err(|_| "无法读取会话文件类型")?
                .is_file()
            {
                continue;
            }
            let path = entry.path();
            if path.extension().and_then(|value| value.to_str()) != Some("json") {
                continue;
            }
            let Some(id) = path.file_stem().and_then(|value| value.to_str()) else {
                continue;
            };
            // 原版本 1 文件通过 /load 显式导入，不当作版本 2 会话。
            if id == "current" {
                continue;
            }
            let saved = self
                .load(id)
                .map_err(|error| format!("无法列出会话 {id}：{error}"))?;
            sessions.push(saved.metadata);
        }
        sessions.sort_by(|a, b| {
            b.updated_at
                .cmp(&a.updated_at)
                .then_with(|| a.id.cmp(&b.id))
        });
        Ok(sessions)
    }

    /// 保留旧文件，将单会话存档导入为具有新 ID 的独立会话。
    pub fn import_legacy(
        &self,
        path: impl AsRef<Path>,
        name: &str,
    ) -> Result<StoredSession, String> {
        self.create_with_history(name, super::load(path)?)
    }

    pub fn import_current(&self) -> Result<StoredSession, String> {
        self.import_legacy(self.directory.join("current.json"), "旧存档导入")
    }

    fn create_with_history(
        &self,
        name: &str,
        history: Vec<HistoryEntry>,
    ) -> Result<StoredSession, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("会话名称不能为空".into());
        }
        validate_history(&history)?;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| "系统时间无效")?;
        // 时间、进程 ID 和进程内计数器组合；写入时还会拒绝覆盖同名文件。
        let id = format!(
            "{:x}-{:x}-{:x}",
            now.as_nanos(),
            std::process::id(),
            NEXT_ID.fetch_add(1, Ordering::Relaxed)
        );
        let session = StoredSession {
            version: VERSION,
            metadata: SessionMetadata {
                id,
                name: name.into(),
                created_at: now.as_secs(),
                updated_at: now.as_secs(),
            },
            history,
        };
        let bytes = serde_json::to_vec_pretty(&session).map_err(|_| "会话序列化失败")?;
        write_archive(&self.path(&session.metadata.id)?, &bytes, false)?;
        Ok(session)
    }

    pub fn load(&self, id: &str) -> Result<StoredSession, String> {
        let bytes = fs::read(self.path(id)?).map_err(|_| "无法读取指定会话")?;
        let session: StoredSession =
            serde_json::from_slice(&bytes).map_err(|_| "会话存档 JSON 格式无效")?;
        // 版本 2、3 的旧历史由 AssistantTurn 的兼容反序列化自动迁移。
        if !matches!(session.version, 2 | 3 | VERSION) {
            return Err("会话存档版本不支持".into());
        }
        if session.metadata.id != id
            || session.metadata.name.trim().is_empty()
            || session.metadata.updated_at < session.metadata.created_at
        {
            return Err("会话元信息无效或 ID 与文件名不匹配".into());
        }
        validate_history(&session.history)?;
        Ok(session)
    }

    /// 使用磁盘上的元信息，只有写入成功后才返回新的更新时间。
    pub fn save(&self, id: &str, history: &[HistoryEntry]) -> Result<SessionMetadata, String> {
        validate_history(history)?;
        let saved = self.load(id)?;
        let mut metadata = saved.metadata;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| "系统时间无效")?
            .as_secs();
        metadata.updated_at = now.max(metadata.updated_at);
        let bytes = serde_json::to_vec_pretty(&serde_json::json!({
            "version": VERSION, "metadata": metadata, "history": history,
        }))
        .map_err(|_| "会话序列化失败")?;
        write_archive(&self.path(id)?, &bytes, true)?;
        Ok(metadata)
    }

    fn path(&self, id: &str) -> Result<PathBuf, String> {
        if id.is_empty()
            || id.len() > 128
            || !id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
        {
            return Err("会话 ID 只能包含英文字母、数字和连字符，长度为 1～128".into());
        }
        Ok(self.directory.join(format!("{id}.json")))
    }
}
