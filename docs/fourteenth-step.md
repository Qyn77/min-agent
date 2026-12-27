# 第 14 步：多协议分层与 Responses / Messages 适配器

前置条件：完成 [第 13 步](thirteenth-step.md)。本步已实现并通过离线验收。目标是把「线协议」从 Agent 循环里彻底摘出去，并接入 OpenAI Responses API 与 Anthropic Messages API 两个不同家族的协议。

## 14.1：先看清谁被写死了

第 5 步以来，`Agent::run` 只做三件事：把历史交给模型、执行工具调用、把结果写回历史。它认得的类型只有 `HistoryEntry`，并不知道 HTTP 报文长什么样。

真正写死 Chat Completions 的地方只有三处：

| 位置 | 写死了什么 | 处理方式 |
| --- | --- | --- |
| `llm/deepseek.rs` 的 `request_body` / `parse_reply` | 整套 Chat 线协议 | 本来就该待在适配器里，按协议拆文件 |
| `tools::definitions()` | 工具描述外层的 `{"type":"function","function":{...}}` 壳 | 拆出协议中立的工具元数据，外壳交给适配器 |
| `message::ModelReply` | 「纯文本」或「纯工具调用」二选一 | 换成可共存的结构体 |

因此这一步不是「再加一层抽象」，而是把已经存在的 `LanguageModel` 边界补严实：`agent.rs` 的循环结构一行都不用改。

## 14.2：`AssistantTurn` 让文本与调用共存

三家协议都允许一次响应里既有过程说明、又有工具调用。旧的二选一枚举装不下，改为结构体：

```rust
pub struct AssistantTurn {
    pub text: Option<String>,
    pub tool_calls: Vec<ToolCall>,
    pub provider_state: Option<serde_json::Value>,
}
```

三个字段各有分工：

- `text`：面向用户的过程文本，例如「我先查一下」。带工具调用时它是过程说明，**不是最终回答**。
- `tool_calls`：本轮的调用列表；为空才算这一轮结束。
- `provider_state`：各家的不透明状态（Anthropic 的 `thinking` 块、Responses 的 `reasoning` 条目等），适配器写入、适配器读回，Agent 既不解读也不关心。

「是不是最终回答」由方法给出判定，而不是再写一遍条件：

```rust
impl AssistantTurn {
    pub fn final_text(&self) -> Option<&str> {
        if !self.tool_calls.is_empty() {
            return None;
        }
        self.text.as_deref().filter(|text| !text.trim().is_empty())
    }
}
```

Agent 的循环于是变成：

```rust
let turn = self.model.chat(&self.history)?;
if turn.tool_calls.is_empty() {
    let answer = turn.final_text().ok_or("模型回复缺少非空文本或工具调用")?.to_string();
    self.history.push(HistoryEntry::ModelReply(turn));
    return Ok(answer);
}
validate_calls(&turn.tool_calls)?;
self.history.push(HistoryEntry::ModelReply(turn.clone()));
for call in turn.tool_calls { /* 执行并记录结果，与之前完全一致 */ }
```

`ModelReply` 枚举保留为便利构造与断言用的类型，并实现 `Into<AssistantTurn>`，所以 `FakeLlm::new(vec![ModelReply::Text(...)])` 这类写法不受影响。

## 14.3：工具元数据不再带协议外壳

`tools.rs` 新增协议中立的元数据：

```rust
pub struct ToolMeta {
    pub name: &'static str,
    pub description: &'static str,
    pub parameters: serde_json::Value,
}

pub fn metadata() -> Vec<ToolMeta> { /* 只给事实，不含任何外壳 */ }
```

外壳由各家适配器自己包：

```text
Chat:      {"type":"function","function":{name, description, parameters}}
Responses: {"type":"function", name, description, parameters, "strict":true}
Messages:  {name, description, "input_schema": parameters}
```

`tools::definitions()` 保留，内部委托给 `llm::chat::tool_definitions(&metadata())`，因此旧调用与测试不受影响。`TOOLS` 注册表、参数校验和 `execute_call` 一行未动——工具在 Rust 这边怎么执行，与它在模型那边怎么被描述，本来就是两件事。

## 14.4：`llm/` 按协议拆文件

```text
src/llm/
├── mod.rs        # trait LanguageModel、FakeLlm、统一入口 Provider、共享 HTTP 辅助
├── chat.rs       # Chat Completions 协议
├── responses.rs  # Responses 协议
└── messages.rs   # Messages 协议
```

三个适配器实现同一个 trait，签名统一为：

```rust
pub trait LanguageModel {
    fn chat(&mut self, history: &[HistoryEntry]) -> Result<AssistantTurn, String>;
}
```

每个文件的内部结构一致：`request_body()` 把中立历史转成本协议 JSON，`parse_reply()` 把响应转回 `AssistantTurn`。公共部分（禁重定向、超时、HTTPS 校验、密钥头校验、错误信息不泄露密钥）收在 `mod.rs` 的 `http_client` / `parse_endpoint` / `validate_key_header` 里，协议文件只留差异。

适配器里不写死任何服务商：端点和密钥由构造参数传入，协议之外的可选请求字段用 `with_extra_body(Some(json!(...)))` 交给调用方决定，适配器不会自作主张地发送某个厂商的特有开关。

## 14.5：三家协议差在哪

同一个「用户要求建目录 → 模型先说一句 → 调 `create_directory` → 回传结果」的往返（协议字段与工具名无关，下文以 `create_directory` 为例）：

| 维度 | Chat Completions | Responses | Anthropic Messages |
| --- | --- | --- | --- |
| 系统提示 | `messages` 里 `role: system` | 顶层 `instructions` | 顶层 `system` |
| 对话容器 | `messages[]` | `input[]` | `messages[]` |
| 工具定义 | `tools[].function.*` | `tools[]` 扁平 + `strict` | `tools[].input_schema` |
| 调用位置 | `message.tool_calls[]` | `output[]` 的 `function_call` | `content[]` 的 `tool_use` |
| 参数格式 | JSON **字符串** | JSON **字符串** | `input` **对象** |
| 关联 ID | `tool_call_id` ↔ `id` | `call_id` ↔ `call_id` | `tool_use_id` ↔ `id` |
| 结果回传 | `role: "tool"` 消息 | `function_call_output` 条目 | `role:"user"` 里的 `tool_result` |
| 结束信号 | `finish_reason` | 顶层 `status` | `stop_reason` |
| 状态 | 无状态 | 可服务端有状态 | 无状态 |

实现里对应的处理：

- **Responses**（`llm/responses.rs`）：请求 `input[]` 按条目拼装；上一轮的 `output` 数组整段原样回放（含 `reasoning`），这是官方对无状态模式的要求，因此存进了 `provider_state`；`call_id` 作为 `ToolCall.id`；结果写成 `function_call_output`。`status` 不是 `completed` 一律视为不完整。
- **Messages**（`llm/messages.rs`）：`system` 提到顶层，`max_tokens` 必填（默认 4096）；整体 `content` 原样回放（含 `thinking` 与签名）；**连续的 `ToolResult` 合并成一条 `role:"user"` 消息**，多个 `tool_result` 排在前，紧随其后的用户文本排在后；工具失败用 `is_error: true` 表达，而不是丢掉错误。
- **Chat**（`llm/chat.rs`）：与第 13 步一致，只把 `content` 与 `tool_calls` 同时非空的情况改为保留过程文本。

## 14.6：统一入口 `Provider`

调用方只需要选协议并给出全部连接配置：

```rust
let model = Provider::chat("https://api.example.com/v1/chat/completions", &key, "your-model")
    .with_extra_body(json!({"thinking":{"type":"disabled"}})) // 可选
    .build()?;

let mut agent = Agent::new(model, 10);
```

`Provider::chat` / `responses` / `messages` 三个构造器签名一致，`build()` 返回 `Box<dyn LanguageModel>`；配合 `impl LanguageModel for Box<dyn LanguageModel>`，动态选择的结果可以直接交给 `Agent`。新增协议时：加一个 `llm/<proto>.rs`，在 `Provider` 里加一个变体、构造器和分支，其余不动。

上层配置集中在 `config.rs`：`ModelConfig::from_env()` 读取 `LLM_PROTOCOL`（chat / responses / messages 之一）、`LLM_ENDPOINT`、`LLM_API_KEY`、`LLM_MODEL`，以及可选的 `LLM_EXTRA_BODY`（JSON 文本，合并到请求体顶层）。适配器本身没有 `from_env`、没有默认端点、没有厂商专属字段。

## 14.7：存档兼容

`AssistantTurn` 用自定义反序列化同时接受新旧形状：

```text
版本 1～3:  {"Text": "..."} 或 {"ToolCalls": [ ... ]}
版本 4:     {"text": "...", "tool_calls": [ ... ], "provider_state": {...}}
```

存档版本 3 → 4，读取兼容 v1/v3 与 v2/v3/v4，写回时升为 4；`[a,b]` 旧参数数组的转换保持原样。`validate_history` 的规则不变（用户消息起、整批调用按 ID 严格配对、完整轮次），只是「最终回答」的判定改为「无工具调用且 `final_text()` 非空」，因此带过程文本的工具调用轮次也能正确保存。

## 怎样体验

三个协议都可用本地模拟服务离线验证：

```sh
cargo test --workspace
```

真实模型（先在 `.env` 或环境变量中配置 `LLM_PROTOCOL`、`LLM_ENDPOINT`、`LLM_API_KEY`、`LLM_MODEL`）：

```sh
cargo run --example chat -- "请调用加法工具计算 17 + 26"
```

切换协议只改 `LLM_PROTOCOL` 和对应的端点、模型名；Responses / Messages 目前只通过本地模拟 HTTP 测试验证，未发送真实 API 请求。

## 验收记录

独立测试 crate 共 85 个测试通过（原 71 + 新增 14），其中与这一步相关的：

- `provider.rs`：统一入口三种协议均可构造，共享配置校验；动态选择的模型可直接交给 Agent；工具元数据中立且与 Chat 外壳逐项对应；`AssistantTurn` 往返、`provider_state` 保留；v1～v3 旧 JSON 形状兼容；`extra_body` 校验与合并。
- `protocols.rs`：Responses 与 Messages 的完整往返、请求字段、`call_id`/`tool_use_id` 关联、`reasoning`/`thinking` 原样回放、失败结果表达、异常 `status`/`stop_reason` 拒绝、整批校验。
- `chat.rs`：新增混合响应保留过程文本、`with_extra_body` 由调用方补充额外字段（未传则请求体无厂商字段）。
- `agent.rs`、`session.rs`：混合响应的历史与校验、存档版本 4 与旧版迁移。

`cargo check --workspace --all-targets`、`cargo test --workspace`、`cargo fmt --all --check`、`cargo clippy --workspace --all-targets` 和 `cargo run --example offline` 通过。

推荐阅读顺序：`AssistantTurn` → `Agent::run_with_events` → `tools::metadata` → `llm/mod.rs` → `llm/chat.rs` → `llm/responses.rs` → `llm/messages.rs` → `session::validate_history`。
