# 第 12 步：多会话管理

前置条件：完成 [第 11 步](eleventh-step.md)。当前状态：12.1 已实现并验收，12.2、12.3 待实现。

这里管理的是多份对话历史，而不是从聊天中提炼偏好的长期记忆。

## 分步目标

| 小节 | 目标 | 状态 |
| --- | --- | --- |
| 12.1 | 独立 ID、名称、创建和更新时间，每个会话一个文件 | 已完成 |
| 12.2 | `/new 名称`、`/sessions`、`/switch <id>`，保存当前会话 | 待实现 |
| 12.3 | 完整回答后自动保存，切换前保存，保存失败保留当前状态 | 待实现 |

## 12.1：将一份存档扩展成多份

原来的 `save(path, history)` 和 `load(path)` 本来就能操作不同路径，但 CLI 固定传入 `.sessions/current.json`。本节增加 `SessionStore`，统一管理某个目录下的会话文件。

```text
.sessions/
├── current.json       # 原有版本 1 存档，继续保留
├── <id-a>.json        # 新会话 A，版本 2
└── <id-b>.json        # 新会话 B，版本 2
```

改动地图：

| 文件 | 职责 |
| --- | --- |
| `src/session.rs` | 保留版本 1 接口与完整性校验，提取共享文件写入函数 |
| `src/session/store.rs` | 定义版本 2 会话，创建、保存、读取与导入 |
| `tests/agent-tests/tests/session.rs` | 通过公开接口验证多存档隔离与错误边界 |

`session.rs` 中 `mod store` 加载子模块，`pub use` 将类型重新导出，所以调用方可以直接使用 `session::SessionStore`。

## 会话数据

新存档的结构示意如下，时间戳仅为演示：

```json
{
  "version": 2,
  "metadata": {
    "id": "abc-123-0",
    "name": "学习 Rust",
    "created_at": 1700000000,
    "updated_at": 1700000000
  },
  "history": []
}
```

`metadata` 表示会话自身的信息，`history` 仍使用原有 `HistoryEntry`，模型回复和工具结果格式不变。`version` 是磁盘格式版本，不是会话 ID。

- ID 由当前 Unix 纳秒、进程 ID 和原子计数器拼接，写入时也拒绝覆盖已有同名文件；生成冲突或同名临时文件存在时返回错误。
- 名称去掉首尾空白后保存，不能为空；不同会话允许同名，因为文件由 ID 区分。
- 创建和更新时间使用 Unix 秒级时间戳。快速连续保存时，两次更新时间可能相同；系统时钟回退时更新时间不倒退。
- 对外传入的 ID 仅允许 1～128 个英文字母、数字和连字符，避免把 `../` 当成文件路径。

## 库接口怎样用

下面是调用顺序示意，可放进自己的 example；下一小节才接入主程序：

```rust,ignore
use rust_mini_agent::session::SessionStore;

let store = SessionStore::new(".sessions");
let a = store.create("学习 Rust")?;
let b = store.create("闲聊")?;

// history 来自当前 Agent；只接受空历史或完整结束的轮次。
let metadata = store.save(&a.metadata.id, agent.history())?;
println!("保存了 {}", metadata.name);

// 恢复 A 时，B 的文件不会改变。
let restored = store.load(&a.metadata.id)?;
agent.restore_history(restored.history)?;
```

`SessionStore` 只保存目录路径，不持有 Agent，也不发送模型请求。`StoredSession` 拥有元信息与历史；恢复时将历史所有权移动给 Agent。

保存根据指定 ID 读取磁盘上的元信息，保留创建时间和名称，更新历史及更新时间，写入成功后返回元信息。不存在的 ID 会报错，不会被 `save` 隐式创建。读取时检查版本、ID 与文件名是否一致、名称、时间顺序及对话完整性。

## 旧存档怎样处理

```rust,ignore
let imported = store.import_legacy(".sessions/current.json", "之前的聊天")?;
```

导入会先通过原来的版本 1 `load` 校验，再创建带新 ID 的版本 2 存档，原文件保留。重复导入会生成不同会话；不会自动去重或自动迁移。当前终端的 `/save`、`/load` 仍然操作 `current.json`，新接口尚未接入终端。

## 文件写入与当前边界

新旧接口共用“同目录临时文件 → 写入并同步 → 发布完整文件”的流程。更新已有存档通过 `rename` 替换；创建新会话通过 `hard_link` 发布，目标存在时失败，避免覆盖其他会话，之后清理临时文件。文件系统不支持硬链接时会报告创建失败。更新覆盖沿用第 10 步的文件系统限制。

本节用于单进程终端场景，尚未实现多个进程同时编辑同一会话的版本锁。文件名 ID 校验也不是针对恶意本地文件系统的隔离机制。存档仍是明文对话，`.sessions/` 仍被 Git 忽略。

## 验收记录

新增 5 个测试，验证：同名会话具有不同 ID，保存 A 不影响 B，重新创建存储对象后恢复 A 并继续聊天；旧文件导入保留原文件且拒绝不完整历史；非法 ID、空名称和不存在的会话；保存失败时保留原存档及已有临时文件；损坏元信息、版本、JSON 和历史均被拒绝。

`cargo check --workspace --all-targets`、`cargo test --workspace`（52 个测试）和 `cargo fmt --all --check` 通过。测试只使用临时目录及假模型，没有读取或修改真实会话文件，没有请求真实 API。

建议阅读顺序：`SessionMetadata` → `StoredSession` → `SessionStore::create` → `load` → `save` → `import_legacy`。下一步实现 12.2，将这些接口连接到终端命令。
