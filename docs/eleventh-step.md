# 第 11 步：显示工具执行过程

前置条件：完成 [第 10 步](tenth-step.md)。当前状态：已实现并验收。

之前默认终端仅显示最终回答，无法直接看到执行过程。本步由 Agent 发出工具开始和完成事件，由 CLI 决定怎样显示；模型、工具注册和会话格式保持原样。

## 改动地图

| 文件 | 职责 |
| --- | --- |
| `src/events.rs` | 定义携带只读引用的工具开始、完成事件 |
| `src/agent.rs` | 新增 `run_with_events`，在实际执行前后通知调用方 |
| `src/main.rs` | 使用回调显示名称、参数、调用 ID、成功结果或错误 |
| 独立测试 crate 的 `tests/events.rs` | 验证顺序、失败、轮数限制及历史不变 |

## 事件的数据结构

```rust
pub enum AgentEvent<'a> {
    ToolStarted(&'a ToolCall),
    ToolFinished(&'a ToolResult),
}
```

枚举代表“当前发生了什么”；括号里的数据提供事件详情。开始事件借用请求，完成事件借用结果，避免为显示过程复制整个数据。

`'a` 表示事件内引用的有效期。回调可以在调用期间读取这些字段，但不能把引用永久保存到别处。测试需要留存记录时，会把关心的数据格式化成自己拥有的 `String`。

工具完成事件同时覆盖成功和失败，区别由 `ToolResult.outcome` 的 `Ok`、`Err` 表达，无需再创建一套错误数据类型。

## 用回调接收事件

新增入口：

```rust,ignore
pub fn run_with_events(
    &mut self,
    input: String,
    mut on_event: impl FnMut(AgentEvent<'_>),
) -> Result<String, String>
```

`on_event` 是调用方提供的函数或闭包。Agent 知道什么时候通知，但不负责终端文案，也不会自己打印事件。

- `impl FnMut(...)`：接收一个能按这个签名反复调用、允许修改捕获状态的回调。
- `mut on_event`：调用 `FnMut` 需要可变借用，因此回调绑定也标记为可变。
- `AgentEvent<'_>`：引用的生命周期由编译器推断，不要求事件借用永久有效。
- 没有写 `-> ...`：这个回调返回 `()`，用于通知，不负责返回 Agent 的最终回答。

为什么允许修改捕获状态？独立测试里有这样的用法：

```rust,ignore
let mut events = Vec::new();
agent.run_with_events(input, |event| {
    // 读取事件，将自己的字符串记录 push 进 events
});
```

闭包借用了外面的可变列表，这就是需要 `FnMut` 的实际场景。调用在当前线程同步发生，没有额外线程、消息队列或异步运行时，也不是模型文本的流式输出。

## Agent 在哪里发出事件

整批校验、记录模型请求后，逐个执行工具：

```rust
for call in calls {
    on_event(AgentEvent::ToolStarted(&call));
    let result = execute_call(call);
    on_event(AgentEvent::ToolFinished(&result));
    self.history.push(HistoryEntry::ToolResult(result));
}
```

开始时临时借用 `call` 通知回调，回调返回后，借用结束，才能把 `call` 的所有权交给 `execute_call`。完成时临时借用 `result`，回调返回后，再把结果移动到历史里。

顺序为 `开始 A → 完成 A → 开始 B → 完成 B`。某个工具返回错误仍发出完成事件并记录错误，然后继续后面的调用。批次校验失败时没有真正开始执行，所以不会发出开始事件。

如果工具已经执行完，但随后达到模型轮数上限，调用方仍会先收到实际执行的事件，再得到 `run_with_events` 返回的轮数错误。

## 为什么原来的 run 还能用

```rust
pub fn run(&mut self, input: String) -> Result<String, String> {
    self.run_with_events(input, |_| {})
}
```

原入口现在委托给新入口，并传入一个忽略所有事件的空闭包，仍只有一份 Agent 循环。已有示例和库调用方不必修改。事件用于观察，不作为新的对话消息，所以保存恢复格式不变，历史里的旧工具结果也不会因为 `/load` 而重放为执行事件。

## CLI 怎样显示

`main.rs` 把原 `agent.run(...)` 换成 `run_with_events(...)`，闭包用 `match` 区分：

```text
ToolStarted            → [调用工具] 名称、参数、ID
ToolFinished + Ok      → [工具结果] 数字、ID
ToolFinished + Err     → [工具失败] 原因、ID
```

回调不返回最终回答；最终回答仍来自 `run_with_events` 的 `Ok(String)`，CLI 在结束后打印「助手：...」。

目前终端默认显示工具轨迹，没有静默开关或日志文件配置。回调只做同步通知，不支持取消、暂停或重试执行；这些都不在本步范围内。

## 验收记录

新增六个测试覆盖：批量事件顺序与 ID；工具失败后的完成事件及后续工具执行；直接文本和模型错误不产生虚假工具事件；无效批次不发开始事件；轮数耗尽前已执行的工具仍产生事件；观察事件不改变最终回答和可序列化历史。

`cargo check --workspace --all-targets`、`cargo test --workspace`（47 个测试）、`cargo build`、`cargo fmt --all --check` 全部通过。

真实 PTY 中运行主程序，请求同一条回复执行 `12 + 8` 和 `30 - 7`。终端先实时输出：

```text
[调用工具] add [12, 8]（ID：A）
[工具结果] 20（ID：A）
[调用工具] subtract [30, 7]（ID：B）
[工具结果] 23（ID：B）
```

这里为方便阅读将实际长 ID 简写为 A、B；同一次调用的开始和完成使用相同 ID。模型随后汇总回答 `12 + 8 = 20`、`30 - 7 = 23`，最后 `/exit` 正常退出。

建议按顺序读：`AgentEvent` → `run` 中的空闭包 → `run_with_events` 的参数 → 工具循环里的两次通知 → `main.rs` 的显示回调。先掌握“谁调用谁”，再看生命周期细节。
