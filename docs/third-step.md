# 第 3 步：让程序执行工具

前置条件：完成 [第 2 步](second-step.md)。当前状态：3.1、3.2 均已验收。

**最近完成：[3.2：用结构体表示一次工具调用](#32用结构体表示一次工具调用)**（在本文后半部分）。

这一阶段最终会有工具调用、调用 ID 和工具结果。先分小步写：3.1 实现加法执行入口，3.2 定义调用与结果；第四步再把它们接入对话消息和 Agent 循环。

## 3.1：先手动调用加法工具

只改 `src/tools.rs` 和 `src/main.rs`，保留前两步的代码。不改假模型，不引入网络或 JSON 库。

在 `tools.rs` 定义一个公开函数，签名如下，方法体由你填写：

```rust,ignore
pub fn execute(name: &str, args: &[i64]) -> Result<i64, String>
```

它接收工具名称和整数参数列表，返回计算结果或错误。

处理顺序：

1. 判断 `name` 是否为 `"add"`，其他名称返回 `Err`，例如「未知工具」。
2. 判断 `args.len()` 是否等于 2，不等于时返回 `Err`，例如「add 需要两个参数」。
3. 检查通过后取 `args[0]`、`args[1]`，相加并返回 `Ok`。必须先检查长度，再按下标取值。
4. 为了避免整数溢出导致 panic，使用 `args[0].checked_add(args[1])`。它返回 `Option<i64>`，用 `match` 处理：`Some(sum)` 返回 `Ok(sum)`，`None` 返回 `Err`，例如「计算结果超出 i64 范围」。

先用熟悉的 `if`、提前 `return` 和 `match` 完成，不必引入工具注册表或复杂错误类型。

## 这次的新语法

| 写法 | 含义 |
| --- | --- |
| `&str` | 借用一段字符串；传工具名时不必创建一个新的 `String` |
| `i64` | 有范围限制的 64 位有符号整数 |
| `&[i64]` | 借用一个整数序列的视图，称为切片；函数不取得参数列表的所有权 |
| `Option<i64>` | 有值是 `Some(value)`，无值是 `None`；这里表示加法结果能否放进 `i64` |

和第二步的区别：`&mut self` 允许修改模型状态；这里的 `&str`、`&[i64]` 只需要读取输入。

## 在 main 中验证

每次用 `match` 处理 `tools::execute(...)` 的结果，成功打印数字，失败打印错误原因。

先从这一条调用开始：

```rust,ignore
tools::execute("add", &[2, 3])
```

`&[2, 3]` 表示借用这个数组，传入时可以作为函数需要的切片。上面只是一条调用表达式，记得自行处理返回的 `Result`。

之后再逐个添加下面的情况：

| 工具名 | 参数 | 预期 |
| --- | --- | --- |
| `"add"` | `&[2, 3]` | `Ok(5)` |
| `"add"` | `&[-2, 3]` | `Ok(1)` |
| `"unknown"` | `&[2, 3]` | 未知工具错误 |
| `"add"` | `&[2]` | 参数数量错误 |
| `"add"` | `&[]` | 参数数量错误，无越界 panic |
| `"add"` | `&[2, 3, 4]` | 参数数量错误 |
| `"add"` | `&[i64::MAX, 1]` | 溢出错误，无 panic |

这里的参数已经由 Rust 限定为整数，因此暂时只检查数量和溢出；接真实模型时再处理 JSON 参数中的缺失字段和类型错误。

## 验收与提交

运行 `cargo fmt`、`cargo check`、`cargo run` 和 `cargo fmt --check`，确认上表各项输出符合预期，错误时程序仍正常运行。

本小节验收后补充记录，作为独立的小步提交即可，建议提交信息：`feat: add validated addition tool`。此时第三步整体还未完成，随后继续 3.2。

想一想：为什么接收 `&[i64]` 就够了，不需要接收 `Vec<i64>` 并取得所有权？

## 3.1 验收记录

功能验收通过。`execute` 根据名称选择工具，确认恰好两个参数后再访问下标；实际加法提取到 `add` 函数，使用 `checked_add` 检查溢出。

运行结果：`2 + 3` 得到 `5`，`-2 + 3` 得到 `1`；未知名称返回「未知工具」；零个、一个、三个参数均返回「参数数量不正确」；`i64::MAX + 1` 返回「整数溢出」。所有错误都通过 `match` 处理，程序正常退出，没有 panic。额外验证的 `0 + 1` 也得到 `1`。

实现使用 `ok_or` 替代提示中的 `match`，同样正确：它将 `Some(sum)` 转为 `Ok(sum)`，将 `None` 转为传入的 `Err`。这里的 `ok_or("整数溢出".to_string())` 会提前构造错误字符串；后续可学习 `ok_or_else` 如何延迟构造，目前无需修改。

`cargo check`、`cargo run` 通过；验收时已执行 `cargo fmt`，随后 `cargo fmt --check` 通过。仍保留第一步说明的字段未读取警告。

下一小节将用数据结构表示“调用哪个工具、传什么参数、这次调用的 ID”，再准备接入 Agent 循环。第三步整体尚未完成。

## 3.2：用结构体表示一次工具调用

现在的 `execute("add", &[2, 3])` 把名字和参数分别传入。本小节将它们放进一个结构体，再给调用加上 ID，方便把结果对应回请求。

这次改 `src/message.rs`、`src/tools.rs` 和 `src/main.rs`。保留已有消息和工具函数，暂时不修改 `FakeLlm`。

### 第一个任务：定义两种数据

在 `message.rs` 新增两个公开结构体，均派生 `Debug`，字段也公开：

| 结构体 | 字段 | 类型 | 用途 |
| --- | --- | --- | --- |
| `ToolCall` | `id` | `String` | 一次调用的标识，例如 `call_1` |
| `ToolCall` | `name` | `String` | 工具名，例如 `add` |
| `ToolCall` | `args` | `Vec<i64>` | 参数，例如 `vec![2, 3]` |
| `ToolResult` | `call_id` | `String` | 原样保存对应请求的 ID |
| `ToolResult` | `outcome` | `Result<i64, String>` | 保存计算成功或失败的结果 |

`ToolResult` 是整个结构体的名字，`Result<i64, String>` 是 Rust 标准库的枚举类型。结构体包住它以后，成功和失败都能携带调用 ID。

两个相同的加法请求也可能有不同 ID。工具名告诉我们“做什么”，ID 告诉我们“这是哪一次”。这里手动填写不同 ID，暂不实现 ID 生成器。

### 第二个任务：写一个连接函数

在 `tools.rs` 引入这两个类型，新增下面的公开函数，函数体留给你填写：

```rust,ignore
pub fn execute_call(call: ToolCall) -> ToolResult
```

函数里只做两件事：

1. 调用已有的 `execute(&call.name, &call.args)`，将返回值保存为 `outcome`。
2. 构造 `ToolResult`，把 `call.id` 放进 `call_id`，把刚才的 `outcome` 放进同名字段并返回。

不用重新写参数校验或加法，也不用在这里用 `?`：无论成功失败，都要把 `Result` 包进 `ToolResult` 返回。

### 所有权提示

`execute_call` 的参数是 `ToolCall`，没有 `&`，因此它会取得调用数据的所有权。内部调用 `execute` 时，只临时借用名称和参数；计算结束后，将 ID 移动到结果里即可，不需要 `.clone()`。

调用方把 `call` 交给 `execute_call(call)` 后，就不能再使用整个 `call`。如需打印请求，放在传入函数之前打印。

### 第三个任务：在 main 中验证

手动创建 `ToolCall`，交给 `execute_call`，然后读取结果的 `call_id`，用 `match` 处理 `outcome`。建议打印“调用 ID + 成功结果或错误原因”，不要只依赖整个结构体的调试输出。

依次验证：

| ID | 工具名 | 参数 | 预期 |
| --- | --- | --- | --- |
| `call_1` | `add` | `vec![2, 3]` | ID 为 `call_1`，结果为 `5` |
| `call_2` | `unknown` | `vec![2, 3]` | ID 为 `call_2`，结果为未知工具错误 |
| `call_3` | `add` | `vec![2]` | ID 为 `call_3`，结果为参数数量错误 |
| `call_4` | `add` | `vec![i64::MAX, 1]` | ID 为 `call_4`，结果为溢出错误 |

成功和错误都必须保留对应 ID，不应 panic。已有的 3.1 演示可以保留。

### 验收与提交

运行 `cargo fmt`、`cargo check`、`cargo run`、`cargo fmt --check`。确认四种结果和 ID 一一对应，旧的示例仍能运行。完成后验收并补文档，再单独提交本小节；建议提交信息为「定义工具调用和结果结构，关联调用 ID」。

这一小节只准备数据和执行入口。下一步再让假模型返回工具调用，并由 Agent 自动执行，不需要现在提前改 `Role` 或 `Message`。

### 3.2 首次检查记录

`ToolCall`、`ToolResult` 的字段类型和 `Debug` 派生已写出，但 `cargo check` 未通过，因此尚未运行程序和格式检查。待调整：

- 两个结构体的字段需要加 `pub`，才能由 `tools.rs` 和 `main.rs` 访问；`pub struct` 不会自动公开字段。
- `outcome` 需要保存 `Result<i64, String>`，不能把成功数字和错误都转成 `String`，否则丢失成功与失败的区别。
- `execute_call` 复用 `execute(&call.name, &call.args)`。当前直接调用 `add` 并访问下标，绕过了参数数量校验；未知工具时局部变量也没有赋值。
- 修好执行入口后，在 `main.rs` 增加本小节的四种调用，确认成功、失败都保留原始 ID。

### 3.2 最终验收记录

字段可见性及 `execute_call` 已由学习者修正，执行入口正确复用 `execute` 并保留 `Result`。应学习者要求，由助手在 `main.rs` 补充四个 `ToolCall`，用 `for` 逐个交给 `execute_call`，再通过 `match` 打印 ID 和结果。

实际输出：`call_1` 成功返回 `5`；`call_2` 返回未知工具错误；`call_3` 返回参数数量错误；`call_4` 返回整数溢出错误。四个 ID 均对应正确，程序正常退出，旧示例仍正常运行。

`cargo check`、`cargo run` 通过；已执行 `cargo fmt`，`cargo fmt --check` 通过。保留先前已说明的字段未读取警告。第三步完成，下一步准备 Agent 循环。
