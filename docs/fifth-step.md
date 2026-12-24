# 第 5 步：接入 DeepSeek 官方 API

> 后续说明（第 14 步）：`src/llm.rs` 与 `src/llm/deepseek.rs` 已重组为 `src/llm/mod.rs` 与 `src/llm/chat.rs`，适配器不再内置端点与环境变量读取，`chat` 返回 `AssistantTurn`。示例与测试已改名为 `examples/chat.rs`、`examples/chat_acceptance.rs`、`tests/chat.rs`，连接配置改由 `LLM_PROTOCOL`、`LLM_ENDPOINT`、`LLM_API_KEY`、`LLM_MODEL` 传入（见 `src/config.rs`）。本步保留当时的文件布局、命令与 `ModelReply` 写法，当前结构见 [第 14 步](fourteenth-step.md)。

前置条件：完成 [第 4 步](fourth-step.md)。供应商已确定为 DeepSeek 官方 API。当前状态：5.1～5.3 已完成；2026-11-12 已通过真实服务验收。

## 本步要得到什么

输入「请调用加法工具计算 2 + 3」，由真实模型决定调用 `add`，Rust 执行工具，结果回传给模型，最后输出回答。工具结果和最终回答都必须来自本次真实链路，不能复用假模型预设。

分三小节推进：

| 小节 | 做什么 | 完成标志 |
| --- | --- | --- |
| 5.1 | 抽出统一模型接口 | Agent 不再绑定 `FakeLlm`，现有演示和测试仍通过 |
| 5.2 | 实现 DeepSeek HTTP 适配器 | 能发送历史和工具说明，将响应转换为项目里的模型回复 |
| 5.3 | 验证完整真实链路 | 至少一次模型发起工具调用，回传实际结果后得到最终回答 |

## 5.1：先让 Agent 支持替换模型

现在 `Agent` 的字段是 `model: FakeLlm`。如果只在这里替换成真实模型，离线测试就无法继续用假模型。先定义二者共同遵守的接口。

这次只改 `src/llm.rs` 和 `src/agent.rs`，暂时不加 HTTP 依赖和密钥配置。教程提供签名，函数体尽量复用现有代码。

### 在 llm.rs 定义 trait

```rust
pub trait LanguageModel {
    fn chat(&mut self, history: &[HistoryEntry]) -> Result<ModelReply, String>;
}
```

`trait` 可以先类比为 TypeScript 的 `interface`：规定一个模型需要提供什么能力。这里的声明只规定签名，不提供函数体。上述片段放在已经引入 `HistoryEntry`、`ModelReply` 的 `llm.rs` 中。

随后为假模型实现接口，形状如下：

```rust,ignore
impl LanguageModel for FakeLlm {
    fn chat(&mut self, _history: &[HistoryEntry]) -> Result<ModelReply, String> {
        // 把原有 chat 的函数体移到这里
    }
}
```

原有 `impl FakeLlm` 保留 `new`。把原有的 `chat` 移进新的 trait 实现，不要留两份相同逻辑；trait 实现的方法前不写 `pub`。

### 在 agent.rs 使用泛型

将导入的 `FakeLlm` 换成 `LanguageModel`，修改这三个位置：

```rust,ignore
pub struct Agent<M: LanguageModel> {
    model: M,
    // history、max_rounds 保持原样
}

impl<M: LanguageModel> Agent<M> {
    pub fn new(model: M, max_rounds: usize) -> Self {
        // 原有构造逻辑不变
    }
    // history 和 run 保留在这里，循环逻辑不变
}
```

`M` 代表某一种模型类型，`M: LanguageModel` 表示这个类型必须实现上述接口。类似 TS 泛型约束 `M extends LanguageModel`，但实际编译机制并不相同。

`Agent::new(FakeLlm::new(...), 3)` 会让编译器自动推断 `M = FakeLlm`，所以当前 main 和测试一般无需改调用写法。未来传入 `DeepSeekLlm` 时，同一份 Agent 循环就可以使用它。

这里先采用同步接口，后续 HTTP 客户端也按同步调用组织，避免这一阶段同时引入异步和运行时。模型请求会阻塞当前线程，对这个单任务命令行教学项目可以接受。

### 5.1 验收

执行：

```sh
cargo fmt --all
cargo check --workspace --all-targets
cargo test --workspace
cargo run
cargo fmt --all --check
```

5 个现有测试仍须通过，演示仍能输出实际加法结果和完整历史。`agent.rs` 不应再引用 `FakeLlm`，`run` 的业务流程保持原样。

想一想：为什么把“怎么调用模型”定义成 trait 后，Agent 的循环就能同时服务于假模型和真实模型？

## 5.2 的接入范围

本项目选定并实现以下范围：

- 定义 `DeepSeekLlm` 并实现 `LanguageModel`，HTTP 和 JSON 的转换集中在模型适配器中。
- 使用 Chat Completions、非流式、关闭思考模式；模型名通过配置提供，接入时按官方可用列表确认。
- 从环境变量读取 `DEEPSEEK_API_KEY` 和 `DEEPSEEK_MODEL`，密钥不写进代码、教程或输出日志。
- 添加 HTTP 客户端和 JSON 库；它们负责传输、序列化，不替代我们手写的 Agent 循环。
- 将 `HistoryEntry` 转为服务端消息，把加法工具的参数定义转换为工具说明；将工具参数解析回本地整数，并保留调用 ID。
- 处理超时、HTTP 失败、无效 JSON 和无效工具参数，不把失败伪装成正常文本回答。
- 协议转换和错误路径测试继续放在独立测试 crate；普通测试不使用真实密钥、不联网。

第五步完成时 `ModelReply` 一条只能承载一次工具调用，适配器明确拒绝多调用响应。后续已在 [第九步](ninth-step.md) 扩展为完整批次，不再拒绝合法的多调用响应。

## 官方协议参考

核对日期：2026-11-12。选用官方 Chat Completions 路径 `/chat/completions`。请求使用 `messages` 发送历史；工具调用后需回传对应 ID 的工具结果。工具函数仍由本地程序执行。[Chat Completions API](https://api-docs.deepseek.com/api/create-chat-completion/)、[Tool Calls 指南](https://api-docs.deepseek.com/guides/tool_calls/)。

本项目先沿用指南的非思考工具调用流程，避免提前增加思考内容的回传处理；真实调用前再核对所选模型的参数。官方协议可能更新，模型名称和调用细节以接入时核对为准。

## 5.3 的验收计划

输入一组未写在假模型预设中的数字，观察真实响应中的工具请求、实际执行结果和后续最终回答，并核对调用 ID。再验证模型直接回答时能正常结束，以及错误和轮数上限仍能退出。

真实请求示例及验收入口已提供，实际结果见本文末尾的 5.3 完成记录。

## 5.1 完成与验收记录

应学习者要求由助手完成。`llm.rs` 新增 `LanguageModel` trait，将假模型的 `chat` 方法移到 `impl LanguageModel for FakeLlm`，构造函数仍留在 `impl FakeLlm` 中。

`agent.rs` 改为 `Agent<M: LanguageModel>`，模型字段及构造参数均使用 `M`。Agent 循环未修改，也不再引用 `FakeLlm`；main 和现有测试的构造方式由编译器自动推断类型，无需改动。

新增测试位于 `tests/agent-tests/tests/model_interface.rs`：定义另一种实现接口的模型，检查两轮调用分别收到一条、三条历史，并从实际工具结果生成「工具算得 9」的回答。它验证同一 Agent 可以接入不同模型，且下一轮模型确实收到更新的历史；这仍是离线测试模型，不代表真实 AI 接入。

`cargo check --workspace --all-targets`、`cargo test --workspace`（6 个测试）、`cargo run`、`cargo fmt --all --check` 全部通过，编译无警告。

阅读顺序：`LanguageModel` 声明 → `impl LanguageModel for FakeLlm` → `Agent<M: LanguageModel>`。先关注“约定、实现、使用”这三处，再看测试里的第二种模型实现。

## 5.2：阅读 HTTP 适配器

应学习者要求由助手实现。`src/llm.rs` 保留接口和假模型，新增 `src/llm/deepseek.rs` 保存真实 HTTP 适配器，通过 `pub use` 暴露 `DeepSeekLlm`。Agent 循环无需修改。

本节新增依赖：`reqwest`（blocking、JSON、TLS 功能）、`serde`（派生反序列化）和 `serde_json`（构造请求与解析参数）。这是 HTTP 与 JSON 库，不是 Agent 框架，也没有使用厂商 SDK。同步接口下，HTTP 库内部的运行时细节由库管理。[reqwest blocking 文档](https://docs.rs/reqwest/0.13.5/reqwest/blocking/)。

### 按这个顺序看

1. `DeepSeekLlm` 的字段：客户端、端点、密钥、模型名。
2. `from_env` 和 `new`：读取配置，连接官方端点，默认请求总超时 60 秒、连接超时最多 10 秒，不跟随重定向。
3. `request_body`：将本地历史变成 JSON，并附上加法工具说明。
4. `impl LanguageModel for DeepSeekLlm` 的 `chat`：发送 POST、检查状态、解析响应。
5. `parse_reply`：将服务端数据转回 `ModelReply`，交给现成的 Agent 循环。
6. `examples/deepseek.rs`：创建真实模型并交给同一个 `Agent`。

### 本地数据和协议数据的对应

| 项目内数据 | 发给 API 的表达 |
| --- | --- |
| 用户 `Message` | `role: user` 和文本 |
| `ModelReply::Text` | `role: assistant` 和文本 |
| `ModelReply::ToolCall` | `assistant` 消息的 `tool_calls`，保留 ID 和名称 |
| `ToolResult` | `role: tool`，`tool_call_id` 对应原请求，内容是结果或错误的 JSON 字符串 |

本地加法参数仍是 `Vec<i64>`，对外定义为有 `a`、`b` 两个整数字段的对象。请求中的工具说明告诉模型应如何生成参数；服务端的 `function.arguments` 本身是字符串，需再次解析 JSON 才能得到整数。参数缺失、非整数、超出 i64 范围或多余字段都会返回适配器错误，该轮不执行工具。

当前模型参数关闭思考和流式输出；正常结束的文本和工具请求分别映射为两个枚举变体。空回复、截断回复、无效 JSON、多调用响应均返回错误。工具执行失败则仍按第四步的方式写回历史，模型可以继续回应。

### 配置与手动运行

在自己的终端中设置两个环境变量：

```sh
export DEEPSEEK_API_KEY='替换为你自己的 API Key'
export DEEPSEEK_MODEL='deepseek-flash'
cargo run --example deepseek -- "请调用加法工具计算 17 + 26"
```

模型名取自本次核对的官方非思考工具调用示例，若账号可用模型变化，以官方可用列表为准。后续已增加 `dotenvy`：可以复制 `.env.example` 为 `.env` 并填写配置，主程序和真实模型示例启动时会自动加载，已有环境变量优先。不要将真实密钥写入版本库。

示例会先打印本次历史，再显示最终回答；失败时打印错误并以非零状态退出。默认 `cargo run` 继续使用假模型。此处只是提供手动运行方式，5.2 并未实际发送真实请求。

### 测试与验收结果

新增测试全部位于独立 crate 的 `tests/deepseek.rs`，使用本机随机端口上的模拟 HTTP 服务，测试真实客户端收发过程，不访问 DeepSeek，也不读取真实密钥。

测试覆盖：请求路径、认证头和工具说明；两轮请求中的调用 ID、参数及实际工具结果；直接文本；省略或置空 `tool_calls`；工具失败回传；无效参数；多调用拒绝；无效和截断响应；HTTP 错误不回显响应正文；请求超时；空历史及无效配置。

5.2 新增 12 个测试，加上原有 6 个，共 18 个离线测试。编译、测试、默认演示与格式检查通过。示例的缺少参数和缺少配置路径也通过手动运行验证。

下一步 5.3 再使用真实密钥验证模型确实发起工具请求，并在收到实际结果后回答；当前离线通过不能替代这项验收。

## 5.3：真实服务验收入口

新增 `examples/deepseek_acceptance.rs`，这是显式运行的验收程序，不会被 `cargo test` 自动执行。配置好前面说明的两个环境变量后，在根目录运行：

```sh
cargo run --example deepseek_acceptance
```

它依次执行两项真实请求流程，正常情况下总共调用模型三次：

1. 请求模型调用 `add` 计算 `173 + 268`，随后调用模型取得最终回答。程序检查历史必须是用户消息、加法请求、工具结果、最终回答四条；参数正确、调用 ID 对应、实际结果为 `441`。
2. 用新的 Agent 请求一句问候，检查直接得到文本且没有工具调用。

程序不以最终文本中出现数字作为工具调用证据，而是检查实际历史和计算结果。最终回答的自然语言是否正确表达 `441`，还需同时阅读输出核对。验收不符合预期或 API 失败时返回非零退出码，不会自动循环重试。

最初准备入口时未配置密钥，因此当时没有发送真实请求。随后学习者在本地配置完成，实际验收结果见下方。

如果由助手代运行，可将配置写入 Git 已忽略的本地 `.env` 后通知助手，无需在聊天中提供密钥。后续已增加 `dotenvy`，验收入口启动时会自动加载配置；无需再由助手手动注入。普通错误和轮数上限由离线测试验证，不发送额外的真实故障请求。

### 5.3 完成记录

2026-11-12，学习者配置完成后，由助手仅读取本地 `.env` 中指定的两个配置项，注入验收子进程，执行 `cargo run --example deepseek_acceptance`。程序退出码为 0。

实际结果：

- 模型主动请求 `add`，参数为 `[173, 268]`。
- 请求和结果 ID 一致，为 `call_00_DKBdk1sQJVMdhS0ufdDT9646`；实际本地执行结果为 `441`。
- 回传工具结果后，模型回答「计算结果是 **441**。（173 + 268 = 441）」，已人工核对数值正确。
- 新 Agent 对普通问候直接返回一句中文，没有调用工具。

第五步真实工具链路与直接回答验收通过。未额外向真实服务发送故障请求，错误和轮数上限仍由已有离线测试覆盖。本地 `.env` 被 Git 忽略，密钥未输出到验收记录。
