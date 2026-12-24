# 第 10 步：保存和恢复会话

> 后续说明（第 14 步）：存档版本已升至 4，`ModelReply` 的序列化形状变为 `AssistantTurn` 的 `text` / `tool_calls` / `provider_state`，读取仍兼容本步的旧形状。当前结构见 [第 14 步](fourteenth-step.md)。

前置条件：完成 [第 9 步](ninth-step.md)。当前状态：已实现并验收。

之前 Agent 的历史仅存在内存中，进程退出后丢失。本步增加 `/save`、`/load`，把完整历史写成 JSON，再在新进程中恢复。这是对话历史持久化，没有额外的记忆模型、检索服务或数据库。

## 怎样使用

```text
你：我叫小乔，请记住。
助手：好的，小乔。
你：/save
会话已保存到 .sessions/current.json。
你：/exit
```

重新 `cargo run`，使用相同模型配置：

```text
你：/load
会话已恢复，替换了当前历史（2 条记录）。
你：我叫什么？
助手：小乔。
```

本步固定使用当前工作目录下 `.sessions/current.json`。没有自动保存、启动自动恢复、多存档选择或文件名参数；再次 `/save` 会覆盖同一存档，`/load` 替换当前历史而非合并。`/clear` 只开始内存中的新会话，不删除已经保存的文件，因此之后仍可 `/load` 回来。

命令都在本地处理，不调用模型。保存和恢复错误会打印提示，继续等待输入；模型调用失败仍沿用第六步策略，报告后结束程序。

## 改动地图

| 文件 | 改什么 |
| --- | --- |
| `src/message.rs` | 为全部历史数据类型派生 `Serialize`、`Deserialize` |
| `src/session.rs` | JSON 文件格式、保存、读取和完整历史校验 |
| `src/agent.rs` | 新增 `restore_history`，校验成功后替换私有历史 |
| `src/main.rs` | 识别 `/save`、`/load`，处理成功和错误 |
| `.gitignore` | 忽略本地 `.sessions/` |
| 独立测试 crate 的 `tests/session.rs` | 文件往返、继续对话、损坏和不完整历史等测试 |

## 第一个新概念：序列化和反序列化

```rust
#[derive(Debug, Serialize, Deserialize)]
pub enum ModelReply {
    Text(String),
    ToolCalls(Vec<ToolCall>),
}
```

`Serialize` 让 serde 知道怎样把 Rust 数据写成外部格式，`Deserialize` 则允许从外部格式重建类型。具体的 JSON 编码工作由 `serde_json` 完成。嵌套在历史中的角色、文本、调用、结果都需要相应实现，因此这些类型都加了派生。

工具结果中的 `Result<i64, String>` 同样可以被序列化，成功值和错误文本都保留。这里用 serde 默认的枚举表示法，例如文本回复会变成 `{"ModelReply":{"Text":"你好"}}`；它是本地存档格式，与发给 DeepSeek 的消息格式不同。

外层存档带版本：

```json
{
  "version": 1,
  "history": []
}
```

当前只接受版本 1，不做旧版本自动迁移。文件只保存历史，不保存 API Key、模型配置、HTTP 客户端或系统提示词。用户实际对话内容会以明文写入存档；系统提示词仍按当前代码在每次请求时加入，模型配置仍来自当前启动环境。

## 为什么保存和加载使用两个结构体

`SavedSession<'a>` 使用 `&'a [HistoryEntry]`：保存时临时借用现有历史，不需要复制整个列表。

`LoadedSession` 使用 `Vec<HistoryEntry>`：读取后需要拥有重建的数据，才能交给 Agent 长期保存。

`'a` 表示保存结构体中的引用与所借用历史之间的有效期关系，并不会让数据自动保留到磁盘或延长原数据生命。保存函数完成序列化后，借用也就不再需要。

## 保存怎样避免破坏旧文件

`session::save` 的顺序：

1. 检查历史是否由完整轮次组成。
2. 序列化成 JSON 字节。
3. 创建必要的父目录。
4. 用 `create_new(true)` 创建同目录的 `current.json.tmp`。
5. 写入并同步文件，关闭文件句柄。
6. 用 `rename` 替换正式存档。

不会一开始就截断旧文件。临时文件已存在时明确失败，不删除别的保存操作或之前异常退出留下的临时文件；自己创建文件后的写入或替换失败会尝试清理自己的临时文件。

重复覆盖和替换已在当前 macOS 文件系统验证。其他系统若不能直接替换既有目标，操作会返回错误，保留原存档；本步没有加入跨平台替换库或断电后的目录持久性保证。

## 加载为什么不止是解析 JSON

JSON 类型正确，不代表对话结构可以继续调用模型。例如工具请求有两个，但只有一个结果，直接恢复就可能产生无效 API 请求。

`validate_history` 按顺序扫描历史：

```text
一轮从用户消息开始
    模型请求一个批次 → 每个请求按原顺序都有匹配 ID 的结果
    可以继续出现另一个工具批次
    最终必须有非空文本回答，结束这一轮
下一轮再从用户消息开始
```

检查批次非空、ID 唯一、工具参数仍为两个整数，并拒绝结果缺失、顺序错误、ID 不匹配、孤立工具结果和缺少最终回答。空历史允许保存和恢复。已经完成的工具错误可以保留，恢复时不会重新执行历史里的工具请求。

这是格式和关联检查，不是存档真实性验证；当前没有签名或内容真实性验证机制。

`load` 完成读取、版本检查和语义校验后才返回列表。`Agent::restore_history` 也先校验再赋值，因此调用方即使直接传入无效列表，也不能破坏当前会话。

CLI 使用：

```rust
let restored = session::load(session::DEFAULT_PATH)
    .and_then(|history| agent.restore_history(history));
```

`and_then` 只在前一步 `Ok(history)` 时执行闭包，接上另一个返回 `Result` 的操作；读取失败时直接保留错误，不调用恢复方法。

## 验收记录

`cargo check --workspace --all-targets`、`cargo test --workspace`（41 个测试）、`cargo build`、`cargo fmt --all --check` 全部通过。

新增十个文件与恢复测试覆盖：完整多工具成功和错误结果往返；新 Agent 从文件继续回答；空历史保存和重复覆盖；不完整保存不覆盖旧文件；无效恢复保留当前历史；缺失、损坏和不支持版本的存档；结果缺失、乱序、ID 错误或重复；不完整消息序列；既有临时文件保护；无法创建父目录的错误。

另用独立子进程验证本地命令：缺失存档时继续运行，空会话保存和加载，清空后加载，重复覆盖，损坏文件错误提示。没有发送模型请求。

真实进程重启验证：

1. 第一次运行中告诉模型「小乔」与会话编号「竹林82」，模型确认。
2. 执行 `/save` 后 `/exit`，关闭进程。
3. 启动新的 `cargo run`，执行 `/load`，恢复两条历史。
4. 追问称呼和会话编号，模型正确回答「小乔；竹林82」。
5. 执行 `/clear` 后再 `/load`，成功恢复原存档，随后退出。

检查测试存档仅包含版本和历史；本次专用测试存档已清理。`.sessions/` 被 Git 忽略，已有 `.DS_Store` 等无关本地文件未修改。

建议按这个顺序阅读：`message.rs` 的两个派生 → `SavedSession` 与 `LoadedSession` → `save`、`load` → `restore_history` → CLI 中的 `and_then`。最后再读 `validate_history` 的双层循环。
