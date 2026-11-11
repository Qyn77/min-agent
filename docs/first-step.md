# 第 1 步：先把对话表示出来

这一轮只改 `src/message.rs` 和 `src/main.rs`。先不写模型请求和工具执行。

## 你要完成的内容

1. 在 `message.rs` 中定义公开枚举 `Role`，包含 `User` 和 `Assistant` 两个变体。
2. 定义公开结构体 `Message`，包含公开字段 `role: Role` 和 `content: String`。
3. 给这两个类型加上 `#[derive(Debug)]`，让它们能用调试格式打印。
4. 在 `main.rs` 中引入它们，创建一个包含两条消息的 `Vec<Message>`。
5. 用 `println!("{history:#?}")` 打印这个列表，然后执行 `cargo run`。

两条消息的内容可以是：用户说「你好」，助手说「你好，我是一个 Rust Agent」。

## 对照你熟悉的 TypeScript

| Rust | 可以先这样理解 |
| --- | --- |
| `enum Role` | 类似 `type Role = 'user' \| 'assistant'` 表达有限选项；Rust 枚举后续还能携带数据 |
| `struct Message` | 定义消息的字段结构，类似 TS 的对象类型；Rust 中会形成具体类型 |
| `String` | 拥有这段文本的字符串类型，所有权后面逐步展开 |
| `Vec<Message>` | 可增长的消息列表，类似 `Message[]` |
| `pub` | 允许模块外访问类型或字段；结构体公开不代表字段自动公开 |
| `#[derive(Debug)]` | 让编译器生成调试输出所需的实现 |

本步不需要提前理解生命周期，也不需要为通过编译到处加 `.clone()`。遇到所有权报错时，先保留报错，我们结合具体代码解释。

## 验收

执行 `cargo run` 能看到两个角色和各自的文本，`cargo check` 通过。完成后试着回答：为什么 `Message` 的 `role` 用 `Role`，比直接用任意字符串更合适？

## 本项目的完成记录

功能已验收：`Role` 包含 `User`、`Assistant`；`Message` 使用公开字段保存角色和文本；`main` 创建 `history: Vec<Message>` 并成功打印两条消息。`cargo check`、`cargo run` 通过。

角色枚举将合法值限制在定义的变体中，能在编译期阻止无效角色；后续用 `match` 处理角色时，还能检查是否遗漏分支。当前先定义两个角色，接入工具时再扩展。

目前编译器会提示字段没有被读取：派生的 `Debug` 输出不计入这项分析。本阶段允许保留该警告，无需添加忽略属性。第二步复验时已运行 `cargo fmt`，格式检查通过。

下一步：[写一个假模型](second-step.md)。
