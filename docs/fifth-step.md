# 第 5 步：接入 DeepSeek 官方 API

前置条件：完成 [第 4 步](fourth-step.md)。供应商已确定为 DeepSeek 官方 API。当前状态：5.1 已实现并验收，5.2 尚未开始；尚未发送任何真实模型请求。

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

## 5.2 的接入计划

<!-- 5.1 的完成记录见下方，教程任务保留以便对照提交学习。 -->

实现前再补具体代码练习，以下是本项目选定的范围：

- 定义 `DeepSeekLlm` 并实现 `LanguageModel`，HTTP 和 JSON 的转换集中在模型适配器中。
- 使用 Chat Completions、非流式、关闭思考模式；模型名通过配置提供，接入时按官方可用列表确认。
- 从环境变量读取 `DEEPSEEK_API_KEY` 和 `DEEPSEEK_MODEL`，密钥不写进代码、教程或输出日志。
- 添加 HTTP 客户端和 JSON 库；它们负责传输、序列化，不替代我们手写的 Agent 循环。
- 将 `HistoryEntry` 转为服务端消息，把加法工具的参数定义转换为工具说明；将工具参数解析回本地整数，并保留调用 ID。
- 处理超时、HTTP 失败、无效 JSON 和无效工具参数，不把失败伪装成正常文本回答。
- 协议转换和错误路径测试继续放在独立测试 crate；普通测试不使用真实密钥、不联网。

当前 `ModelReply` 一条只能承载一次工具调用。HTTP 接入时需要明确处理多调用响应，不能只取第一条而丢弃剩余请求；具体处理会在 5.2 中实现。

## 官方协议参考

核对日期：2026-11-12。选用官方 Chat Completions 路径 `/chat/completions`。请求使用 `messages` 发送历史；工具调用后需回传对应 ID 的工具结果。工具函数仍由本地程序执行。[Chat Completions API](https://api-docs.deepseek.com/api/create-chat-completion/)、[Tool Calls 指南](https://api-docs.deepseek.com/guides/tool_calls/)。

本项目先沿用指南的非思考工具调用流程，避免提前增加思考内容的回传处理；真实调用前再核对所选模型的参数。官方协议可能更新，模型名称和调用细节以接入时核对为准。

## 5.3 的验收计划

输入一组未写在假模型预设中的数字，观察真实响应中的工具请求、实际执行结果和后续最终回答，并核对调用 ID。再验证模型直接回答时能正常结束，以及错误和轮数上限仍能退出。

当前没有配置真实请求，也没有做线上验收。下一步继续 5.2。

## 5.1 完成与验收记录

应学习者要求由助手完成。`llm.rs` 新增 `LanguageModel` trait，将假模型的 `chat` 方法移到 `impl LanguageModel for FakeLlm`，构造函数仍留在 `impl FakeLlm` 中。

`agent.rs` 改为 `Agent<M: LanguageModel>`，模型字段及构造参数均使用 `M`。Agent 循环未修改，也不再引用 `FakeLlm`；main 和现有测试的构造方式由编译器自动推断类型，无需改动。

新增测试位于 `tests/agent-tests/tests/model_interface.rs`：定义另一种实现接口的模型，检查两轮调用分别收到一条、三条历史，并从实际工具结果生成「工具算得 9」的回答。它验证同一 Agent 可以接入不同模型，且下一轮模型确实收到更新的历史；这仍是离线测试模型，不代表真实 AI 接入。

`cargo check --workspace --all-targets`、`cargo test --workspace`（6 个测试）、`cargo run`、`cargo fmt --all --check` 全部通过，编译无警告。

阅读顺序：`LanguageModel` 声明 → `impl LanguageModel for FakeLlm` → `Agent<M: LanguageModel>`。先关注“约定、实现、使用”这三处，再看测试里的第二种模型实现。
