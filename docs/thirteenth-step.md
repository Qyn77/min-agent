# 第 13 步：通用工具参数与文件操作

> 后续说明（第 14 步）：存档版本已升至 4，`ModelReply` 升级为 `AssistantTurn`，`tools` 增加协议中立的 `metadata()`，Chat 外壳移入 `src/llm/chat.rs`。当前结构见 [第 14 步](fourteenth-step.md)。
>
> 后续说明（第 15 步）：本步注册的 `add` / `subtract` / `multiply` / `divide` / `current_time` 五个演示工具已移除，当前工具为五个文件工具 + 一个受控 `shell` 工具；本步正文与「10 个工具」的描述保留当时的语境，见 [第 15 步](fifteenth-step.md)。

前置条件：完成 [第 12 步](twelfth-step.md)。本步已实现并通过离线验收。之前讨论的历史角色统一暂缓，本步先扩展实际工具能力。

## 13.1：工具不再只有整数

之前所有工具都接收 `Vec<i64>`、返回 `i64`。文件工具需要路径和文本，目录列表需要返回一组条目，所以这两处改为 JSON：

```rust
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub args: serde_json::Value,
}

pub struct ToolResult {
    pub call_id: String,
    pub outcome: Result<serde_json::Value, String>,
}
```

这里省略了 derive 和兼容反序列化属性，完整实现见 `src/message.rs`。`Value` 可以表示对象、数组、字符串、数字等 JSON 数据，类似 JS 中 JSON.parse 的返回值。工具参数统一要求对象；成功结果允许不同 JSON 类型。

例如：

```json
{"name":"add","args":{"a":2,"b":3}}
```

对应成功结果是数字 `5`。读文件的参数和成功结果则是：

```json
{"path":"notes/hello.txt"}
```

```json
{"path":"notes/hello.txt","content":"你好 Rust"}
```

使用 `Value` 不意味着随意接受参数。每个工具仍有带 `#[serde(deny_unknown_fields)]` 的参数结构体，例如 `WriteArguments { path: String, content: String }`。`decode<T: DeserializeOwned>` 将 JSON 转为对应结构体，字段缺失、类型错误和多余字段会失败。

## 13.2：注册与执行

工具注册表的每一项包含名称、说明、参数 schema、参数验证函数及执行函数。新增工具时，需要同时提供说明、schema、参数结构和执行实现。

当前 10 个工具：

| 工具 | 参数 | 成功结果 |
| --- | --- | --- |
| `add` | `a, b`：i64 | 整数和 |
| `subtract` | `a, b`：i64 | 整数差 |
| `multiply` | `a, b`：i64 | 整数积 |
| `divide` | `a, b`：i64 | 向零截断的整数商 |
| `current_time` | `{}` | `unix_seconds` 和 `timezone: UTC` |
| `list_directory` | `path` | 路径及按名称排序的直接子项 |
| `create_directory` | `path` | 路径及 `created: true`，表示目录已确保存在 |
| `read_file` | `path` | 路径和 UTF-8 文本 |
| `write_file` | `path, content` | 路径和写入字节数 |
| `edit_file` | `path, old_text, new_text` | 路径、替换次数和写入字节数 |

算术操作使用 checked 系列方法处理溢出；除零会返回错误。时间工具返回时间戳，没有自动格式化成本地日期字符串。

模型适配器会先完整解析一批调用，并按每个工具的参数结构校验，通过后才交给 Agent。因此第二项的参数类型错误时，第一项文件写入也不会执行。路径、文件是否存在和旧文本能否匹配等执行条件仍在实际调用时检查。

批次不是事务：某个工具运行失败时记录错误，后面的工具继续执行，前面已完成的文件改动不会回滚。互相依赖的操作应先等待上一步的实际结果，再发起下一步调用。

## 13.3：文件工具工作目录

`ToolExecutor` 保存文件工作目录。`Agent` 持有一个执行器，执行工具时调用它的方法：

```rust,ignore
let agent = Agent::new(model, 10);
// 默认使用当前程序目录下的 workspace/，首次文件操作时创建。

let agent = Agent::with_tools(model, 10, ToolExecutor::new("my-files"));
// 库调用方可显式指定目录，测试则使用临时目录。
```

执行器不存进会话文件。切换或恢复会话沿用当前运行时的执行器，不会从存档里读取一个任意目录。

默认路径映射：

```text
工具参数 path = notes/hello.txt
实际文件位置 = <程序工作目录>/workspace/notes/hello.txt
```

只有文件工具接触 `workspace/`；源代码、`.env` 和 `.sessions/` 在它外面。不要给参数重复添加 `workspace/`。根目录列表传 `{"path":"."}`。

路径检查拒绝绝对路径、任何 `..` 片段以及根目录或路径中出现的符号链接。目录列表可以显示符号链接的名称和类型，但不会跟随读取。调用方指定的工作目录祖先由调用方信任；这些检查适用于本地单进程工具，并不是操作系统级沙箱，也不防御其他进程同时恶意更换目录的竞争。

## 13.4：新建和修改文件

`write_file` 只创建不存在的新文件，父目录必须存在，可以先调用 `create_directory`。已有文件或目录会返回错误。

`edit_file` 的流程：

1. 读取普通 UTF-8 文件。
2. 检查 `old_text` 非空，且在文件中恰好出现一次，包括重叠匹配。
3. 生成替换后的文本并检查大小。
4. 写入同目录临时文件并同步，再核对原文件未变化，保留权限并替换。

例如，先读到文件内容 `你好 Rust`，再传入：

```json
{
  "path":"notes/hello.txt",
  "old_text":"Rust",
  "new_text":"Agent"
}
```

得到 `你好 Agent`。如果旧文本出现两次，应提供更完整的上下文；如果不存在，应重新读取。空的 `new_text` 可以删除唯一匹配片段。

新建文件也先写临时文件，再通过硬链接发布完整文件，目标已存在时绝不覆盖。文件系统不支持硬链接时会返回失败；已有临时文件也不会被接管。临时文件名为 `.<文件名>.agent-tmp`，失败时只清理本次创建的临时文件。

单个文本文件与修改后的内容最多 64 KiB；读取时最多读限制加一个字节，超限报错。列表最多 200 项，不递归。当前不提供删除、移动、执行 shell 命令或任意二进制处理。

系统提示词要求只在用户提出创建或修改任务时写入，并在修改前读取确认；实际执行不再弹出额外确认。文件内容作为任务数据处理，不作为系统指令。

## 13.5：存档兼容

新写入的单会话与多会话存档都使用版本 3。旧的单会话版本 1 和多会话版本 2 仍可读取，其中 `[a,b]` 参数通过自定义反序列化转换成 `{"a":a,"b":b}`，整数成功结果直接成为 JSON 数字。

读取不修改旧文件，下一次保存才写入新版。旧数组必须恰好包含两个 i64 整数，拒绝少项、多项或错误类型。未知的新版本仍拒绝读取；旧版程序无法反向读取版本 3。

历史校验继续检查完整轮次、调用批次和结果 ID；参数结构改为检查 JSON 对象，不再硬编码“必须两个整数”。工具失败记录也属于有效历史，不会要求历史中的旧工具仍存在或重新执行它们。

恢复历史不重放文件工具。另一方面，文件操作执行成功后，如果后续模型请求失败或轮数耗尽，文件改动已经发生，不会随着会话未保存而回滚。终端模型调用上限调整为 10，以覆盖建目录、写入、读取、修改等多步任务。

## 怎样体验

无需密钥：

```sh
cargo run --example file_tools
```

示例会在 `workspace/demo-<时间>/note.txt` 写入“你好 Rust”，读取、修改为“你好 Agent”，再次读取并列目录，保留文件供查看。`workspace/` 已被 Git 忽略。

真实聊天：

```sh
cargo run
```

输入：

```text
请创建 notes 目录，在 notes/hello.txt 写入“你好 Rust”，然后读取文件，把 Rust 改成 Agent，最后重新读取确认。
```

如果同名文件已存在，助手应读取后使用精确修改，不能声称新建覆盖成功。

## 验收记录

独立测试 crate 共 71 个测试通过，覆盖：

- 10 个注册工具的 schema、参数验证和实际执行，以及四则运算边界、时间戳。
- 中文和嵌套路径的新建、读取、修改和列表；拒绝覆盖、空匹配、重复及重叠匹配、缺失旧文本。
- 路径穿越、绝对路径、文件及目录符号链接、根目录符号链接、临时文件占用、缺失父目录。
- UTF-8、64 KiB 文件限制、200 项目录限制和失败时保留原文件。
- Agent 真实文件操作循环、结构化结果保存恢复、恢复时不重复写入。
- 本地模拟 DeepSeek 的写入→读取→修改→结果回传，包括参数 JSON 和调用 ID；同批第二项参数错误阻止第一项写入。
- 版本 1、2 的旧整数参数读取与版本 3 保存，以及损坏旧数组拒绝读取。

`cargo check --workspace --all-targets`、`cargo test --workspace`、`cargo fmt --all --check`、`cargo run --example offline` 和 `cargo run --example file_tools` 通过。文件示例已实际生成并读取“你好 Agent”。没有发送真实模型 API 请求；真实模型选择这些新工具的行为可按上述终端步骤体验。

推荐阅读顺序：`ToolCall.args` → `ToolResult.outcome` → `ToolSpec` → `decode` → `ToolExecutor` → `files.rs` → Agent 的执行调用 → DeepSeek 的参数转换 → 存档兼容。
