//! 单进程文件工具：拒绝目录穿越和符号链接，使用临时文件发布写入。

use super::{EditArguments, PathArguments, ToolExecutor, WriteArguments, decode};
use serde_json::{Value, json};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Component, Path, PathBuf},
};

pub const MAX_FILE_BYTES: usize = 64 * 1024;
const MAX_ENTRIES: usize = 200;

impl ToolExecutor {
    fn resolve(&self, relative: &str) -> Result<PathBuf, String> {
        let path = Path::new(relative);
        if relative.trim().is_empty()
            || path
                .components()
                .any(|part| !matches!(part, Component::Normal(_) | Component::CurDir))
        {
            return Err("路径必须是工作目录内的相对路径，不能包含 ..".into());
        }
        // 根目录本身也不能是符号链接；祖先目录由调用方选择并信任。
        if fs::symlink_metadata(&self.workspace).is_ok_and(|meta| meta.file_type().is_symlink()) {
            return Err("工作目录不能是符号链接".into());
        }
        fs::create_dir_all(&self.workspace).map_err(|_| "无法创建工作目录")?;
        let mut target = self
            .workspace
            .canonicalize()
            .map_err(|_| "无法读取工作目录")?;
        for part in path.components() {
            if let Component::Normal(name) = part {
                target.push(name);
                match fs::symlink_metadata(&target) {
                    Ok(meta) if meta.file_type().is_symlink() => {
                        return Err("文件工具不允许操作符号链接".into());
                    }
                    Ok(_) => {}
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                    Err(_) => return Err("无法检查目标路径".into()),
                }
            }
        }
        Ok(target)
    }
}

fn read_text(path: &Path) -> Result<String, String> {
    if !fs::metadata(path)
        .map_err(|_| "文件不存在或无法读取")?
        .is_file()
    {
        return Err("目标不是普通文件".into());
    }
    let file = File::open(path).map_err(|_| "无法读取文件")?;
    let mut bytes = Vec::new();
    file.take((MAX_FILE_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| "文件读取失败")?;
    if bytes.len() > MAX_FILE_BYTES {
        return Err("文件超过 64 KiB 限制".into());
    }
    String::from_utf8(bytes).map_err(|_| "文件不是有效的 UTF-8 文本".into())
}

pub(super) fn read_file(executor: &ToolExecutor, args: &Value) -> Result<Value, String> {
    let args: PathArguments = decode(args)?;
    let content = read_text(&executor.resolve(&args.path)?)?;
    Ok(json!({"path":args.path,"content":content}))
}

pub(super) fn list_directory(executor: &ToolExecutor, args: &Value) -> Result<Value, String> {
    let args: PathArguments = decode(args)?;
    let mut entries = Vec::new();
    for entry in fs::read_dir(executor.resolve(&args.path)?).map_err(|_| "目录不存在或无法读取")?
    {
        if entries.len() == MAX_ENTRIES {
            return Err("目录超过 200 项限制".into());
        }
        let entry = entry.map_err(|_| "无法读取目录条目")?;
        let kind = entry.file_type().map_err(|_| "无法读取条目类型")?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| "目录包含非 UTF-8 文件名")?;
        entries.push(json!({"name":name,"kind":if kind.is_symlink(){"symlink"}else if kind.is_dir(){"directory"}else if kind.is_file(){"file"}else{"other"}}));
    }
    entries.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    Ok(json!({"path":args.path,"entries":entries}))
}

pub(super) fn create_directory(executor: &ToolExecutor, args: &Value) -> Result<Value, String> {
    let args: PathArguments = decode(args)?;
    fs::create_dir_all(executor.resolve(&args.path)?).map_err(|_| "无法创建目标目录")?;
    Ok(json!({"path":args.path,"created":true}))
}

fn publish(path: &Path, content: &str, original: Option<&str>) -> Result<(), String> {
    if content.len() > MAX_FILE_BYTES {
        return Err("内容超过 64 KiB 限制".into());
    }
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("目标文件名无效")?;
    let temporary = path.with_file_name(format!(".{name}.agent-tmp"));
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&temporary)
        .map_err(|_| "无法创建临时文件，请检查父目录或临时文件占用")?;
    let result = (|| {
        file.write_all(content.as_bytes())
            .map_err(|_| "文件写入失败")?;
        file.sync_all().map_err(|_| "文件同步失败")?;
        drop(file);
        if let Some(original) = original {
            // 再核对一次，避免把读取之后已变化的内容覆盖掉。
            if fs::symlink_metadata(path)
                .map_err(|_| "原文件已变化")?
                .file_type()
                .is_symlink()
                || read_text(path)? != original
            {
                return Err("原文件已变化，请重新读取后修改".into());
            }
            let permissions = fs::metadata(path)
                .map_err(|_| "无法读取文件权限")?
                .permissions();
            fs::set_permissions(&temporary, permissions).map_err(|_| "无法保留文件权限")?;
            fs::rename(&temporary, path).map_err(|_| "无法替换原文件")?;
        } else {
            // 新建时禁止覆盖，包括已存在的符号链接。
            fs::hard_link(&temporary, path)
                .map_err(|_| "无法创建文件：目标已存在或文件系统不支持硬链接")?;
            let _ = fs::remove_file(&temporary);
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

pub(super) fn write_file(executor: &ToolExecutor, args: &Value) -> Result<Value, String> {
    let args: WriteArguments = decode(args)?;
    let path = executor.resolve(&args.path)?;
    if fs::symlink_metadata(&path).is_ok() {
        return Err("目标已存在，write_file 只创建新文件".into());
    }
    publish(&path, &args.content, None)?;
    Ok(json!({"path":args.path,"bytes_written":args.content.len()}))
}

pub(super) fn edit_file(executor: &ToolExecutor, args: &Value) -> Result<Value, String> {
    let args: EditArguments = decode(args)?;
    if args.old_text.is_empty() {
        return Err("old_text 不能为空".into());
    }
    let path = executor.resolve(&args.path)?;
    let original = read_text(&path)?;
    // 包括重叠匹配，避免 aaa 中的 aa 被误判为唯一。
    let matches = original
        .char_indices()
        .filter(|(index, _)| original[*index..].starts_with(&args.old_text))
        .count();
    if matches != 1 {
        return Err("old_text 必须在文件中恰好出现一次，请重新读取并提供更完整的旧文本".into());
    }
    let updated = original.replacen(&args.old_text, &args.new_text, 1);
    publish(&path, &updated, Some(&original))?;
    Ok(json!({"path":args.path,"replacements":1,"bytes_written":updated.len()}))
}
