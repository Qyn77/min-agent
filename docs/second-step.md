# 第 2 步：写一个假模型

> 后续说明（第 14 步）：`src/llm.rs` 已重组为 `src/llm/mod.rs`，`FakeLlm` 的返回值也由 `ModelReply` 升级为 `AssistantTurn`。本步保留当时的写法与思路，当前结构见 [第 14 步](fourteenth-step.md)。

前置条件：完成 [第 1 步](first-step.md)。本步状态：已验收，成功和错误分支均已运行验证。

本轮只改 `src/llm.rs` 和 `src/main.rs`。目标是按顺序取出预设回复，先不联网。假模型不会理解问题，它帮助我们观察调用过程，后面再用于验证 Agent 循环。

## 你要完成的内容

1. 在 `llm.rs` 引入 `crate::message::Message`。
2. 定义公开结构体 `FakeLlm`，用私有字段 `responses: Vec<Message>` 保存剩余回复。
3. 在 `impl FakeLlm` 中实现下面两个公开方法。先按签名自行填写方法体：

```rust,ignore
pub fn new(responses: Vec<Message>) -> Self
pub fn chat(&mut self) -> Result<Message, String>
```

`new` 把传入的回复列表存到结构体中。`chat` 先判断列表是否为空：为空返回 `Err` 和明确的错误文本；否则取出第一条回复并返回 `Ok`。当前列表很短，可以用 `Vec::remove(0)`，先检查为空，避免越界 panic。

这一步的 `chat` 暂时不接收对话历史，只练习消耗预设回复；接入 Agent 循环时再补充历史参数。

4. 在 `main.rs` 引入 `FakeLlm`，创建一个可变实例，预设两条助手回复，例如「第一条回复」「第二条回复」。保留第一步的消息类型。
5. 连续调用三次 `chat()`，使用 `match` 分别处理 `Ok(message)` 和 `Err(error)`，打印结果。不要用 `unwrap()` 处理预期会发生的耗尽错误。

## 先理解这几个概念

| 写法 | 含义 | TypeScript 对照 |
| --- | --- | --- |
| `impl FakeLlm` | 给类型定义关联函数和方法 | 类的构造逻辑及方法定义 |
| `Self` | 当前正在实现的类型，此处是 `FakeLlm` | 可以先理解为当前类的类型名 |
| `FakeLlm::new(...)` | 不依赖已有实例的关联函数；`new` 是命名惯例 | 类似用工厂函数创建实例 |
| `&mut self` | 临时、独占地借用实例，允许修改剩余回复 | 类似会修改实例状态的方法，但 Rust 会检查借用 |
| `let mut model` | 允许通过这个绑定修改模型状态 | TS 的 `const` 仍可改对象字段，Rust 这里需要 `mut` |
| `Result<Message, String>` | 成功是 `Ok(Message)`，失败是 `Err(String)` | 类似显式的成功或失败联合类型，不是 Promise |

`new` 会取得传入列表的所有权；`chat` 借用模型并把取出的消息交给调用者。先不用添加 `.clone()`，也不用为这个同步假模型引入 `async` 或 trait。

## 验收要求

- 第一次调用得到「第一条回复」。
- 第二次调用得到「第二条回复」，证明顺序正确且第一条已被取走。
- 第三次调用返回错误，程序正常结束，没有 panic。
- `cargo check`、`cargo run`、`cargo fmt --check` 通过。先执行 `cargo fmt` 统一格式。

完成后解释两个问题：为什么实例需要 `mut`？为什么这里的方法用 `&mut self`，而不是 `self`？

## 提交前

验收后在这里补充实际结果，并同步 README 的进度。建议本步提交信息为 `feat: add scripted FakeLlm for step 2`，与本步文档一起提交。

## 首次验收记录

`cargo check`、`cargo run` 通过。`chat` 已正确使用 `&mut self`，先检查空列表，再取出首条消息，分别返回 `Err` 或 `Ok`。

待完成：

1. 将公开字段 `messages` 调整为私有字段 `responses`，用 `new(responses: Vec<Message>)` 接收预设回复，避免创建后从外部直接赋值。
2. 预设回复单独创建为两条 `Assistant` 消息。当前直接把含有 `User` 的 `history` 放进回复列表，首次调用实际返回的是用户消息。
3. 连续调用三次，通过 `match` 分别处理成功和错误。目前只调用一次并调试打印整个 `Result`，尚未验证第二条回复和耗尽行为。
4. 执行 `cargo fmt`，再运行 `cargo fmt --check`；当前格式检查未通过。

以上补齐后再验收，本次尚未判定第二步完成。

## 第二次验收记录

私有字段 `responses` 和 `new(responses: Vec<Message>)` 已正确实现。回复列表与 `history` 分开创建，三条预设回复均为 `Assistant` 消息。

实际执行结果：前三次 `chat()` 依次返回「第一条回复」「第二条回复」「第三条回复」，第四次返回 `Err("没有消息")`，程序正常退出，没有 panic。练习中的“两条回复加一次耗尽”扩展为“三条回复加一次耗尽”，同样验证了顺序消费和空列表处理。

`cargo check`、`cargo run` 通过；验收时已执行 `cargo fmt`，随后 `cargo fmt --check` 通过。仍保留第一步说明的字段未读取警告。

核心功能通过。练习要求中的成功分支处理尚可补充：前三次目前直接打印 `Result`，第四次使用 `match`，实际只进入了 `Err` 分支。可以把前三次也改成 `match`，亲自观察 `Ok(msg)` 如何取出 `Message`。这不影响已经验证的假模型功能。

## 最终验收记录

第二次调用已使用 `match`，实际进入 `Ok(msg)` 分支，取出并打印「第二条回复」对应的 `Message`；第四次调用进入 `Err(e)` 分支并打印「没有消息」。其余两次保留 `Result` 的调试输出，方便对照解包前后的区别。成功和错误处理的学习目标均已完成。

`cargo check`、`cargo run` 通过，三条回复顺序正确，耗尽后正常退出。验收时已再次执行 `cargo fmt`，随后 `cargo fmt --check` 通过；字段未读取警告仍与第一步一致。

输出小建议：`print!` 不自动换行，当前第二条与第三条回复会显示在同一行；需要每条独占一行时可改成 `println!`。
