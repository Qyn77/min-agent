# 第 12 步：多会话管理

前置条件：完成 [第 11 步](eleventh-step.md)。当前状态：12.1～12.2 已实现并验收，12.3 待实现。

这里管理的是多份对话历史，而不是从聊天中提炼偏好的长期记忆。

## 分步目标

| 小节 | 目标 | 状态 |
| --- | --- | --- |
| 12.1 | 独立 ID、名称、创建和更新时间，每个会话一个文件 | 已完成 |
| 12.2 | `/new 名称`、`/sessions`、`/switch <id>`，保存当前会话 | 已完成 |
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

下面是调用顺序示意，可放进自己的 example；12.2 已将这些接口接入主程序：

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

导入会先通过原来的版本 1 `load` 校验，再创建带新 ID 的版本 2 存档，原文件保留。重复导入会生成不同会话；不会自动去重或自动迁移。12.1 阶段终端尚未接入；12.2 开始 `/save` 保存当前 ID 对应的存档，`/load` 执行此导入流程。

## 文件写入与当前边界

新旧接口共用“同目录临时文件 → 写入并同步 → 发布完整文件”的流程。更新已有存档通过 `rename` 替换；创建新会话通过 `hard_link` 发布，目标存在时失败，避免覆盖其他会话，之后清理临时文件。文件系统不支持硬链接时会报告创建失败。更新覆盖沿用第 10 步的文件系统限制。

本节用于单进程终端场景，尚未实现多个进程同时编辑同一会话的版本锁。文件名 ID 校验也不是针对恶意本地文件系统的隔离机制。存档仍是明文对话，`.sessions/` 仍被 Git 忽略。

## 验收记录

新增 5 个测试，验证：同名会话具有不同 ID，保存 A 不影响 B，重新创建存储对象后恢复 A 并继续聊天；旧文件导入保留原文件且拒绝不完整历史；非法 ID、空名称和不存在的会话；保存失败时保留原存档及已有临时文件；损坏元信息、版本、JSON 和历史均被拒绝。

`cargo check --workspace --all-targets`、`cargo test --workspace`（52 个测试）和 `cargo fmt --all --check` 通过。测试只使用临时目录及假模型，没有读取或修改真实会话文件，没有请求真实 API。

建议阅读顺序：`SessionMetadata` → `StoredSession` → `SessionStore::create` → `load` → `save` → `import_legacy`。接着阅读下面的 12.2 终端流程。


## 12.2：在终端选择会话

`src/main.rs` 现在只负责加载环境变量、创建模型和 Agent，再把标准输入输出与 `SessionStore` 交给 `src/cli.rs` 的 `run_chat`。交互循环移入库模块，是为了让独立测试 crate 可以用假模型和内存输入输出，运行与主程序相同的命令处理逻辑。

```rust,ignore
pub fn run_chat<M: LanguageModel>(
    input: impl BufRead,
    output: impl Write,
    agent: Agent<M>,
    store: SessionStore,
) -> Result<(), String>
```

`BufRead` 提供逐行读取，`Write` 提供打印和刷新。实际运行传入标准输入输出；测试传入字符串字节和 `Vec<u8>`。入口要求空历史的 Agent，启动时创建一个已存档的空会话，不会自动选择最近会话。

循环中保留三个关键状态：

- `agent`：当前对话历史及模型，切换通过 `restore_history` 替换历史。
- `current`：当前会话的 ID、名称和时间，用于保存和显示。
- `dirty`：当前历史是否有尚未保存的完整回答。

### 命令操作

| 命令 | 行为 |
| --- | --- |
| `/new 名称` | 创建空存档并切换，名称可以包含空格 |
| `/sessions` | 列出 ID、名称、更新时间，`*` 标记当前项 |
| `/switch ID` | 校验并加载完整 ID 对应的存档，再更新当前项 |
| `/save` | 保存到当前 ID 对应的文件，成功后清除 `dirty` |
| `/load` | 导入存储目录中的 `current.json` 为新会话并切换 |
| `/clear` | 创建空的“新会话”并切换，旧存档保留 |
| `/exit` | 正常退出 |

输入以 `/` 开头时进入本地命令分支，未知命令和错误参数会显示用法，不交给模型。普通文本仍调用 `run_with_events`，工具过程显示保持不变。

列表接口 `SessionStore::list()` 按更新时间降序、相同时间按 ID 升序排列。目录不存在时返回空列表，忽略目录、临时文件和旧的 `current.json`；其他 JSON 会话必须完整有效，损坏时报告 ID，不静默隐藏。当前实现读取每个存档的完整历史来校验，适合学习项目的小规模会话，尚未维护单独索引。

### 手动保存与切换保护

12.2 暂不自动保存。模型给出完整回答后 `dirty = true`；有未保存内容时 `/new`、`/switch`、`/clear`、`/load` 和 `/exit` 会拒绝执行，提示先 `/save`。

切换先完成目标读取和历史校验，再替换当前历史及元信息；失败时留在当前会话。保存只有成功后才清除未保存标记；磁盘错误不会让后续切换绕过保护。`/switch` 即使目标是当前 ID，也遵循相同保护，避免读盘覆盖内存的新内容。

EOF（Ctrl-D）无法继续等待用户输入，因此打印未保存提示后退出；强制终止和模型错误同样不会自动保存本轮。退出前使用 `/save`。自动保存及相应失败处理放在 12.3。

### 手动体验

```text
/new 学习 Rust
我的名字是小乔
/save
/sessions
/new 闲聊
你好
/save
/switch <学习 Rust 那一项的完整 ID>
我之前告诉过你我的名字是什么？
/save
/exit
```

重启后 `/sessions` 再 `/switch ID`，可以继续之前的对话。每次启动会多创建一个空的“新会话”，当前还没有删除和重命名命令。多进程同时编辑的限制沿用 12.1。

### 12.2 验收

独立测试 crate 新增 `tests/cli.rs`，6 个测试通过真实命令循环验证：A/B 往返切换及重启后上下文隔离；未保存保护；保存失败后保留历史、原文件及临时文件；非法命令不调用模型；导入旧档并继续聊天；列表排序、文件筛选及损坏档报告后仍可切换完好会话。

`cargo check --workspace --all-targets`、`cargo test --workspace`（58 个测试）及 `cargo fmt --all --check` 通过。验收使用临时目录和假模型，不修改用户真实会话，不发送模型 API 请求。

另已 `cargo build` 并在临时工作目录运行实际主程序，依次执行列表、新建、保存、清空、失败切换及退出，确认生成 3 份独立空存档。使用占位环境变量，仅执行本地命令，未发送模型请求；真实模型的跨会话对话可按上方步骤手动体验。
