# 第 8 步：增加减法工具并统一注册

> 后续说明（第 14 步）：`tools::definitions()` 改为委托 `llm::chat::tool_definitions(&tools::metadata())`，`tools` 只提供协议中立的工具元数据，Chat 外壳移入 `src/llm/chat.rs`；真实模型示例已改名为 `examples/chat.rs`。当前结构见 [第 14 步](fourteenth-step.md)。

前置条件：完成 [第 7 步](seventh-step.md)。当前状态：已实现并验收。

本步将之前写在 DeepSeek 适配器中的工具说明移到 `tools.rs`，增加 `subtract`，让真实模型按问题选择加法或减法。Agent 循环不需要修改。

## 改动地图

| 文件 | 改什么 |
| --- | --- |
| `src/tools.rs` | 注册表、工具说明生成、按名称执行、共享参数转换、减法实现 |
| `src/llm/deepseek.rs` | 从 tools 获取说明和参数转换，不再硬编码加法 schema |
| `src/prompts.rs` | 按工具说明选择加法或减法，不只要求调用 add |
| `tests/agent-tests/tests/tools.rs` | 验证已注册工具可执行、顺序、负数、溢出和调用 ID |
| `tests/agent-tests/tests/deepseek.rs` | 验证两个工具都被发送、减法请求实际执行并回传 |

## 一份注册表连接说明和实现

在 `tools.rs` 中找到：

```rust
struct ToolSpec {
    name: &'static str,
    description: &'static str,
    run: fn(i64, i64) -> Result<i64, String>,
}
```

`name` 是模型需要使用的工具名，`description` 告诉模型用途和参数含义，`run` 保存本地函数指针。`&'static str` 在这里引用源码中的字符串字面量，整个程序运行期间有效，不必创建 `String`。

`run: fn(...) -> ...` 表示字段里存放一个符合签名的函数。注册时的 `run: subtract` 只是保存函数，不会立即执行；只有 `subtract(a, b)` 或 `(tool.run)(a, b)` 才会实际计算。

`TOOLS` 数组注册 `add`、`subtract`。同一份数组有两个用途：

1. `definitions()` 遍历数组，生成发送给模型的工具名称、说明和参数 schema。
2. `execute()` 遍历数组，查到模型指定的名称，再调用对应的本地函数。

这样不会出现“工具说明新增了减法，但执行入口仍只认识 add”的两份列表不一致问题。注册表在编译时确定，修改后重新编译；没有动态注册或管理界面。

## 按名称找到函数

`execute` 中的查找链：

```rust
let tool = TOOLS
    .iter()
    .find(|tool| tool.name == name)
    .ok_or("未知工具")?;
```

逐步看类型：

```text
TOOLS.iter()         → 借用注册表条目的迭代器
.find(...)          → Option<&ToolSpec>
.ok_or("未知工具") → Result<&ToolSpec, &str>
?                   → 取出 &ToolSpec，或者提前返回错误
```

随后先确认参数数量为 2，再调用：

```rust
(tool.run)(args[0], args[1])
```

括号表示先取出函数指针字段，再调用它。这次仍由 Rust 程序执行工具，模型只是决定名称和参数。

## 两个工具共用参数格式

目前两个工具都接收两个整数，因此共享：

- `BinaryArguments { a: i64, b: i64 }`：反序列化 API 的 JSON 参数。
- `parse_arguments()`：JSON 字符串转换成本地 `Vec<i64>`，保持先 a 后 b。
- `arguments_json()`：将历史里的本地参数转回 JSON，供下一轮模型请求携带。

参数缺失、非整数、超出 i64 范围、出现额外字段仍会报错。`definitions()` 为两个工具生成相同结构的参数 schema，但说明不同；减法明确约定 `a - b`，不能交换。

这还不是支持任意工具参数的通用框架。以后加入查天气、读文件等不同参数形状时，需要继续扩展参数类型和 schema，不能仅添加一个不同签名的函数就自动接入。本步保持现有 `ToolCall.args: Vec<i64>` 与 `ToolResult.outcome: Result<i64, String>`。

## 减法如何避免溢出

```rust
pub fn subtract(a: i64, b: i64) -> Result<i64, String> {
    a.checked_sub(b).ok_or("整数溢出".to_string())
}
```

与加法的 `checked_add` 相同，超出整数范围时返回错误，不 panic。例如 `i64::MIN - 1` 和 `i64::MAX - (-1)` 都会溢出；普通 `3 - 8` 则正确返回 `-5`。

## 完整执行路径

```text
tools::definitions() → API 请求中的 tools
模型选择 subtract 并返回参数字符串
DeepSeek 适配器调用 tools::parse_arguments()
得到 ToolCall { name: subtract, args: [17, 26], ... }
Agent 调用 execute_call()
execute() 在 TOOLS 中查到 subtract → checked_sub → -9
Agent 记录工具结果，交给模型继续回答
```

第八步完成时，每条模型回复仍只支持一次工具调用。后续已在 [第九步](ninth-step.md) 扩展为 `ToolCalls(Vec<ToolCall>)`，同一条回复可提出多个请求。

## 验收记录

`cargo check --workspace --all-targets`、`cargo test --workspace`（26 个测试）、`cargo fmt --all --check` 全部通过。新增六个测试，覆盖注册表可执行性、减法顺序和负数、溢出及参数数量错误、调用 ID、参数转换往返、HTTP 减法链路。既有加法及无效 JSON 测试继续通过。

真实模型通过 `examples/deepseek.rs` 验证；只用自然语言提出问题，没有在问题里指定工具名：

| 用户输入 | 模型请求 | 实际工具结果 | 最终回答 |
| --- | --- | --- | --- |
| 请计算 31 加上 42 | `add`，参数 `[31, 42]` | `73` | `31 + 42 = 73` |
| 请计算 17 减去 26，注意不要颠倒顺序 | `subtract`，参数 `[17, 26]` | `-9` | `17 − 26 = −9` |

两次历史都包含模型提出的正确工具名、原始调用 ID、匹配 ID 的执行结果及最终文本，不仅是观察最终数字。两个进程均以退出码 0 结束。

阅读顺序建议：`TOOLS` 注册项 → `execute` → `definitions` → 适配器中的引用。想做一个小练习，可以解释为什么减法的参数顺序需要在说明和参数转换中同时保持一致。
