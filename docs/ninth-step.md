# 第 9 步：一条回复调用多个工具

> 后续说明（第 14 步）：`ModelReply::ToolCalls` 分支已改为 `AssistantTurn` 的 `turn.tool_calls`，模型适配器迁至 `src/llm/chat.rs`。本步保留当时的写法，当前结构见 [第 14 步](fourteenth-step.md)。

前置条件：完成 [第 8 步](eighth-step.md)。当前状态：已实现并验收。

用户要求分别计算两个互不依赖的结果时，模型可以在同一条回复里提出多个工具请求。本步让 Agent 保留整批请求，逐个执行并关联结果，再交给模型继续回答。

这表示一次模型回复携带多个请求，本地执行仍是按顺序进行，没有引入线程或异步并发。模型也可以选择在不同轮次分别请求工具，两种方式都支持。

## 数据类型怎么变

旧写法：

```rust
ToolCall(ToolCall)
```

新写法：

```rust
ToolCalls(Vec<ToolCall>)
```

同一个变体可以表示一个请求或多个请求，单工具请求用 `vec![call]` 即可，无需保留两种变体。前几步文档中的旧代码片段表示当时的版本，阅读当前代码以本步的新类型为准。

每次模型提出请求，只记录一条 `HistoryEntry::ModelReply`，其中携带整个列表。每个工具执行结果仍各自是一条 `ToolResult`。

```text
用户消息
模型请求：[add / ID A, subtract / ID B]
工具结果：ID A → 20
工具结果：ID B → 23
模型最终回答
```

## 改动地图

| 文件 | 职责 |
| --- | --- |
| `src/message.rs` | 模型回复携带 `Vec<ToolCall>` |
| `src/tools.rs` | 在执行前检查非空批次、非空名称和 ID、批次内 ID 唯一 |
| `src/llm/deepseek.rs` | 解析全部调用，下一轮把整个列表放进同一条 assistant 消息 |
| `src/agent.rs` | 保存整批请求，顺序执行并记录全部结果 |
| `examples/multi_tools.rs` | 显式运行真实批量工具验收 |
| 独立测试 crate | 验证请求和结果关联、错误行为、轮数上限 |

既有离线演示、单工具验收入口和测试均迁移为新变体，仍可运行。

## 先完整解析，再执行

官方响应的 `tool_calls` 是数组，每项带有独立 ID、名称和 JSON 参数字符串。核对依据：[DeepSeek Chat Completions API](https://api-docs.deepseek.com/api/create-chat-completion/)。

`parse_reply` 使用下面的结构处理整个数组：

```rust,ignore
let calls: Vec<ToolCall> = tool_calls
    .into_iter()
    .map(|call| {
        // 检查类型并解析这项参数，返回 Result<ToolCall, String>
    })
    .collect::<Result<_, String>>()?;
```

这里每次 `map` 产生一个 `Result`，`collect` 的目标也是 `Result`：所有项成功时，得到 `Ok(Vec<ToolCall>)`；遇到第一项错误时得到 `Err`，不返回半批成功数据。`?` 再将错误返回给 Agent。

因此第二个请求参数无效时，第一个请求也不会被执行。解析完成后，`validate_calls` 再检查 ID 等关联信息。Agent 也会校验一次，确保假模型或后续其他适配器不能绕过批次检查。

重复 ID 仅在同一批中检查，不要求不同批次之间使用相同规则。目前工具参数仍限定为两个整数，没有加入任意 JSON 工具。

## Agent 怎样执行整批

在 `run()` 的 `ModelReply::ToolCalls(calls)` 分支中：

1. 校验整批请求。
2. 复制列表保存到一条模型历史记录。
3. `for call in calls` 逐项交给 `execute_call`。
4. 每项都记录一个对应 ID 的结果。
5. 整批结束后才进行下一次模型调用。

某个工具返回未知工具、参数数量错误或整数溢出时，它的结果是 `Err`，仍会记录，并继续执行剩余调用。其他调用的成功结果不会丢失。这里没有事务回滚，也没有并行调度。

区别是：协议层参数 JSON 无效导致整批拒绝；执行层某个工具失败则作为工具结果回传。下一轮模型可以根据成功和失败的结果继续处理。

一轮仍表示一次模型调用。即使这一轮请求两个工具，也只消耗一轮；如果最大轮数只有 1，会执行并记录两个结果，然后报告轮数耗尽，不再请求最终回答。

## 回传消息的格式

适配器把整批列表放在同一条 assistant 消息的 `tool_calls` 数组里，再按历史顺序追加各条 `role: tool` 消息。每条结果的 `tool_call_id` 对应其原始请求 ID。

不能把一批拆成多条只包含单个请求的 assistant 消息，也不能只回传其中一个结果。协议测试检查了一个请求批次、两个 ID、两个结果和顺序。

## 验收记录

`cargo check --workspace --all-targets`、`cargo test --workspace`（31 个测试）、`cargo fmt --all --check` 全部通过，旧的 `cargo run --example offline` 仍能运行。

新增五个测试，覆盖：某个工具失败后其他工具继续执行；整批共用一个模型轮次；空批次、重复 ID 和空 ID 被拒绝；HTTP 中一条 assistant 消息完整回传两个请求及结果；第二个参数无效时不产生部分执行。旧的“多调用被拒绝”用例改为检查重复 ID 的无效批次。

真实验收入口：

```sh
cargo run --example multi_tools
```

通过 `.env` 配置调用真实模型，要求同一条回复请求加法和减法。实际历史为：

```text
用户：分别计算 12 + 8 和 30 - 7
模型同一条回复：add(12, 8)、subtract(30, 7)，ID 不同
工具结果：20、23，各自 ID 匹配
最终回答：12 + 8 = 20；30 - 7 = 23
```

示例检查必须为一批两个调用、两个正确结果，并人工核对最终文本；本次退出码为 0。模型是否选择同一批次由其实际生成决定，所以验收问题明确要求一次提出两个请求，示例不会把分两轮执行也算成批量验收通过。

阅读顺序建议：`ModelReply` → `parse_reply` 中的 `collect` → `Agent::run` 中的 `for` → `request_body` 中整个 `tool_calls` 数组的重建。
