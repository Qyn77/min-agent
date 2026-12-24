# 第 4 步：连接模型与工具

> 后续说明（第 14 步）：`ModelReply` 已升级为可同时携带过程文本与工具调用的 `AssistantTurn`，`src/llm.rs` 重组为 `src/llm/mod.rs`。本步保留当时的二选一枚举与写法，当前结构见 [第 14 步](fourteenth-step.md)。

前置条件：完成 [第 3 步](third-step.md)。当前状态：4.1～4.3 已实现并验收。

当前阅读入口：先读 **4.2：保存完整对话历史**，再读本文末尾的 **4.3：Agent 循环**。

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

## 4.2：保存完整对话历史

这一小节改 `message.rs`、`llm.rs`、`main.rs`，暂不写 `agent.rs`。目标是手动走通一次完整交互并记录历史；4.3 再把重复流程收进 Agent 循环。

### 任务一：让历史容纳三种记录

现有的 `Vec<Message>` 只能保存角色和文本。在 `message.rs` 新增公开枚举 `HistoryEntry`，派生 `Debug`，包含：

| 变体 | 携带的数据 | 用途 |
| --- | --- | --- |
| `Message` | `Message` | 用户消息或普通文本消息 |
| `ModelReply` | `ModelReply` | 模型返回的文字或工具请求 |
| `ToolResult` | `ToolResult` | 工具执行结果及对应 ID |

沿用 4.1 携带数据的枚举写法即可。三种数据装入同一个枚举后，就能用 `Vec<HistoryEntry>` 按顺序存放。已有类型全部保留；其中 `Message` 保留早期文本演示，新的模型回复统一记录到 `ModelReply` 变体。

### 任务二：让模型入口接收历史

把 `FakeLlm::chat` 的签名改为：

```rust,ignore
pub fn chat(&mut self, _history: &[HistoryEntry]) -> Result<ModelReply, String>
```

记得引入 `HistoryEntry`。返回预设回复的函数体保持原样。所有调用位置都要补上传入的历史，例如 `llm.chat(&history)`；这个 `history` 必须是 `Vec<HistoryEntry>`。

`&[HistoryEntry]` 只借用历史用于读取，不会把列表从调用方拿走。参数名以 `_` 开头，是明确表示假模型暂时不读取它，避免未使用参数警告。真实模型接入时才会把历史发送到 API。

### 任务三：手动完成一次交互

第一步的旧 `history: Vec<Message>` 示例可以改名为 `text_history` 并保留。在假模型演示处，另建可变的 `history: Vec<HistoryEntry>`，按下面的顺序操作，替换 4.1 原来的三次打印循环：

1. 放入一条用户消息「计算 2 + 3」，使用 `HistoryEntry::Message(...)` 包装。
2. 沿用 4.1 的两条假模型预设：`call_demo` 的加法请求，以及文本「计算结果是 5」。
3. 第一次调用 `llm.chat(&history)`，通过 `match` 取得 `ModelReply::ToolCall(call)`。
4. 执行该工具，并依次向历史追加模型的工具请求、工具执行结果。
5. 第二次调用 `llm.chat(&history)`，取得文本回答，追加到历史。
6. 打印完整历史，最后第三次调用模型确认耗尽错误；错误不作为成功的模型回复追加到历史。

每次调用都处理 `Err`；预期工具请求时意外得到文本，或预期文本时意外得到工具请求，也要打印明确提示。匹配与类型之间的写法，可参考 4.1 的示例。

### 保存请求再执行，怎么处理所有权？

`execute_call` 会取得 `ToolCall` 的所有权，但我们还需要把原始请求放进历史。本小节可以给 `ToolCall` 添加 `Clone` 派生：

```rust,ignore
#[derive(Debug, Clone)]
```

然后用下面的顺序连接已有函数：

```rust,ignore
let result = execute_call(call.clone());
history.push(HistoryEntry::ModelReply(ModelReply::ToolCall(call)));
history.push(HistoryEntry::ToolResult(result));
```

这次复制是有明确用途的：原请求进入历史，复制品交给执行函数。`String` 和 `Vec<i64>` 都能被复制，所以 `ToolCall` 可以派生 `Clone`；目前无需给所有类型添加 `Clone`。历史中仍先记录请求，再记录结果，虽然执行函数已提前计算出结果。

### 验收

最终历史恰好四条，顺序为：

```text
用户消息：计算 2 + 3
模型工具请求：call_demo / add / [2, 3]
工具结果：call_demo / Ok(5)
模型文本回答：计算结果是 5
```

工具结果必须来自实际的 `execute_call`，不能手写 `Ok(5)`。两次模型调用分别接收到长度为 1、3 的历史；可在调用前临时打印 `history.len()` 观察。第三次调用应接收到四条历史并返回耗尽错误，历史仍为四条。

注意：即使传入了真实工具结果，`FakeLlm` 仍按预设返回文本，不会理解历史。这个步骤验证数据流和记录顺序，尚未验证真实模型推理。

运行 `cargo fmt`、`cargo check`、`cargo run`、`cargo fmt --check`，确保第三步的手动工具验证仍正常。完成后验收、补文档、单独提交，建议提交信息为「记录完整工具交互历史并传入模型接口」。

## 4.3：Agent 循环

应学习者要求，助手完成了 4.2 和 4.3 的实现。4.2 描述的手动流程已经收进 `src/agent.rs`，`main.rs` 直接调用 Agent；模型耗尽等错误路径放在测试里验证，不再由主程序额外消耗一次回复。

### 从哪里看代码

1. `message.rs`：`HistoryEntry` 把普通消息、模型回复和工具结果放进统一的历史类型；`ToolCall` 派生 `Clone`，供执行和记录共用请求数据。
2. `llm.rs`：`chat(&mut self, _history: &[HistoryEntry])` 接收历史，但假模型仍仅按顺序消耗预设回复。
3. `agent.rs`：先读 `Agent` 的三个字段，再读 `new`、`history`，最后读 `run`。测试独立放在 `tests/agent-tests/tests/agent.rs`，可以第二遍再看。
4. `main.rs`：找到 `Agent::new(...)`，看如何传入模型及轮数上限，随后调用 `run` 并逐项展示完整历史。旧的消息演示、手动工具验证仍保留。

### Agent 保存什么

| 私有字段 | 类型 | 用途 |
| --- | --- | --- |
| `model` | `FakeLlm` | 当前模型及剩余预设回复 |
| `history` | `Vec<HistoryEntry>` | 当前实例积累的对话历史 |
| `max_rounds` | `usize` | 每次 `run` 最多调用模型的次数 |

`new(model, max_rounds)` 创建实例，`history(&self)` 返回只读切片，让调用方检查记录。当前实例会保留历史；多轮真实聊天、失败恢复和重试策略仍留给后续步骤。

### run 做什么

入口为 `run(&mut self, input: String) -> Result<String, String>`：

```text
轮数为 0 → 返回配置错误，不修改历史
追加用户消息
在轮数上限内重复：
    把当前历史交给模型
    模型失败 → 返回错误
    模型给文本 → 记录回答并返回
    模型请求工具 → 执行，依次记录请求和结果，继续下一轮
轮数耗尽 → 返回错误，保留已有历史
```

一轮等于一次模型调用，所以“一次工具请求 + 一次最终回答”需要两轮。即使最后一轮请求工具，也会执行并记录结果，然后返回轮数上限错误，不再调用模型。

`let reply = self.model.chat(&self.history)?;` 中的 `?` 表示：成功时取出 `ModelReply`；失败时立即将错误交给 `run` 的调用方。工具失败则不同：它保存在 `ToolResult.outcome` 中写回历史，允许模型下一轮提出修正或说明错误。

代码中两处复制都有具体用途：`call.clone()` 让请求能同时用于执行和历史记录；`text.clone()` 让回答同时保存在历史里并返回给调用方。没有给整段历史添加复制操作。

### 完成与验收记录

`cargo run` 实际显示：

```text
Agent 最终回答：计算结果是 5
完整对话历史：
User：计算 2 + 3
模型请求工具：ID=call_demo，名称=add，参数=[2, 3]
工具结果：ID=call_demo，Ok(5)
模型回答：计算结果是 5
```

这里的 `Ok(5)` 来自实际加法工具；最终文本仍来自预设假模型，没有真实模型理解或网络调用。

`cargo check`、`cargo run`、`cargo fmt --check` 通过，编译无警告。`cargo test` 的 5 个测试全部通过，覆盖：完整记录顺序及 ID、工具失败后继续取得回复、轮数耗尽不消费下一条回复、模型失败立即退出、零轮数不修改历史。

建议动手观察：把 `main.rs` 中 Agent 的轮数上限从 `3` 改为 `1` 后运行，应该得到轮数上限错误，历史中已有工具结果但没有最终回答。观察完改回原值。

第四步完成。下一步接真实模型 API，将历史和工具说明真正发给模型，并解析模型提出的调用。

## 测试目录调整

按学习者要求，5 个 Agent 测试已迁至独立 crate `tests/agent-tests`。主项目新增 `src/lib.rs` 作为公共入口，主程序和测试均引用同一份实现，`agent.rs` 中不再混放测试。

测试只使用公开接口；轮数上限用例先确认本轮停止，再通过下一次 `run` 验证预设回复没有被提前消费，不再访问私有 `model` 字段。

迁移后已通过 `cargo check --workspace --all-targets`、`cargo test --workspace`（5 个测试）、`cargo run` 和 `cargo fmt --all --check`。单独运行测试 crate 可使用 `cargo test -p rust-mini-agent-tests`。
