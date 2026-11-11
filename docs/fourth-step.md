# 第 4 步：连接模型与工具

前置条件：完成 [第 3 步](third-step.md)。当前状态：4.1 已实现并验收，4.2 尚未开始。

前三步已经分别有消息、假模型和工具。本阶段将它们连接成“模型提出调用 → 程序执行 → 记录结果 → 再调模型”的循环。先从表达模型回复开始，每次只实现一小节。

## 4.1：让模型返回文字或工具调用

现在 `FakeLlm::chat()` 只能返回 `Message`，无法明确表达“请执行这个工具”。本小节增加一种模型回复枚举，并调整假模型。改 `message.rs`、`llm.rs`、`main.rs`；暂不改 `agent.rs`。

### 任务一：定义回复枚举

在 `message.rs` 新增公开枚举 `ModelReply`，派生 `Debug`，包含两个变体：

| 变体 | 携带的数据 | 含义 |
| --- | --- | --- |
| `Text` | `String` | 模型直接给出文本回答 |
| `ToolCall` | 现有的 `ToolCall` 结构体 | 模型请求程序执行一次工具调用 |

Rust 枚举不仅能像 `Role` 那样列出名字，还能在每个选项里携带不同类型的数据。写法示例：

```rust
enum Example {
    Number(i64),
    Label(String),
}
```

照这个形状自己定义 `ModelReply`。`ModelReply::ToolCall` 是枚举变体的路径，括号里放的是一个 `ToolCall` 结构体实例，两者可以同名。

本教学版本每条回复最多请求一次工具调用，之后有需要再扩展为多个。已有的 `Role`、`Message`、`ToolCall` 和 `ToolResult` 都保留。

### 任务二：调整假模型

在 `llm.rs` 引入 `ModelReply`，将以下类型替换：

| 位置 | 原类型 | 新类型 |
| --- | --- | --- |
| 私有字段 `responses` | `Vec<Message>` | `Vec<ModelReply>` |
| `new` 的参数 | `Vec<Message>` | `Vec<ModelReply>` |
| `chat` 的返回值 | `Result<Message, String>` | `Result<ModelReply, String>` |

原有“先判空，再取首条”的逻辑可以保持不变。回复耗尽仍返回错误。

### 任务三：调整 main 中的假模型演示

第一步的 `history` 打印和第三步的手动工具验证保留。只替换第二步的预设回复及其调用演示：

1. 第一条预设回复用 `ModelReply::ToolCall(...)`，里面放 `id = "call_demo"`、`name = "add"`、`args = vec![2, 3]` 的调用。
2. 第二条用 `ModelReply::Text(...)`，文本为「计算结果是 5」。
3. 连续调用 `chat()` 三次，通过 `match` 分别处理以下情况。

匹配的形状提示（自行填写分支内容）：

```rust,ignore
match llm.chat() {
    Ok(ModelReply::Text(text)) => { /* 打印文本 */ }
    Ok(ModelReply::ToolCall(call)) => { /* 打印调用 ID、工具名和参数 */ }
    Err(error) => { /* 打印模型错误 */ }
}
```

`Ok(...)` 取出成功的模型回复，内部再匹配它是 `Text` 还是 `ToolCall`。可以写三次，也可以用 `for _ in 0..3` 重复执行同一段匹配逻辑。

本小节只打印模型提出的调用，先不执行它。第二条文本也是预设内容，不能据此声称模型读取了工具计算结果。

### 验收

- 第一次返回工具请求，打印 `call_demo`、`add` 和 `[2, 3]`。
- 第二次打印「计算结果是 5」。
- 第三次返回耗尽错误，没有 panic。
- 前三步的其他演示仍正常运行。
- `cargo fmt`、`cargo check`、`cargo run`、`cargo fmt --check` 通过。

想一想：相比用文本写一句“请调用 add”，用 `ModelReply::ToolCall` 表达请求有什么好处？

验收后补充结果并单独提交本小节，建议提交信息为「用枚举区分模型文本回复和工具调用」。

## 4.1 完成与验收记录

学习者已开始定义 `ModelReply` 并调整假模型的预设列表，应要求由助手补齐 `Debug` 派生、`chat` 返回类型和 `main` 演示。

`main` 用 `for _ in 0..3` 连续调用假模型，通过嵌套模式 `Ok(ModelReply::...)` 取出两种回复，实际输出为：

```text
模型请求工具：ID=call_demo，名称=add，参数=[2, 3]
模型文本回复：计算结果是 5
模型错误：没有消息
```

工具请求分支只打印请求，未自动执行。文字仍是预设回答，尚无模型读取工具结果的能力。第一步的对话打印及第三步的手动工具验证均正常运行。

`cargo check`、`cargo run`、`cargo fmt --check` 通过，已执行 `cargo fmt`。仍有第一步说明的 `Message` 字段未读取警告。

阅读代码时重点对照：`Result` 区分模型调用成功与失败；成功以后，`ModelReply` 再区分文本和工具请求。这是两层不同的选择。

## 后续小节

- 4.2：表示包含工具请求和工具结果的对话历史，并让模型入口接收历史。
- 4.3：实现 Agent 循环，自动执行工具、写回结果、继续调用模型，并设置轮数上限。

这些小节开始前再补具体教程，现在先完成 4.1。
