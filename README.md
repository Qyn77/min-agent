# Rust Mini Agent

一个用 Rust 从零手写的最小 Agent 学习项目：直接调用模型 API，自行实现模型与工具之间的执行循环。通过逐步实现消息类型、工具调用、会话记忆和事件通知，学习 Agent 原理与 Rust 语法。

支持终端多轮聊天、6 个工具、批量调用、工具执行显示，以及多会话创建、列表、切换与自动保存。工具包括五个文件工具，以及一个在 `workspace/` 内执行非交互命令、带超时与输出上限的受控 `shell` 工具。LLM 层按协议拆分，内置 Chat Completions、Responses 与 Messages 三个协议适配器；协议、端点、密钥、模型名及额外请求字段全部由上层配置传入，代码中不写死任何具体服务商。包含逐步教程及独立测试 crate。

最终目标：输入一句话 → 模型提出工具调用 → Rust 执行工具 → 把结果交回模型 → 输出最终回答。

## 目录怎么分

```text
rust-mini-agent/
├── Cargo.toml       # 项目元信息和依赖，类似 package.json
├── Cargo.lock       # Cargo 生成的依赖锁文件
├── README.md        # 目录说明、学习顺序和验收目标
├── docs/
│   ├── first-step.md  # 第 1 步：消息类型
│   ├── second-step.md # 第 2 步：假模型
│   ├── third-step.md  # 第 3 步：工具（分小节实现）
│   ├── fourth-step.md # 第 4 步：模型回复与 Agent 循环
│   ├── fifth-step.md  # 第 5 步：DeepSeek 官方 API
│   ├── sixth-step.md  # 第 6 步：终端多轮聊天
│   ├── seventh-step.md # 第 7 步：系统提示词管理
│   ├── eighth-step.md  # 第 8 步：工具注册与选择
│   ├── ninth-step.md   # 第 9 步：同一回复中的多个工具调用
│   ├── tenth-step.md   # 第 10 步：保存和恢复会话
│   ├── eleventh-step.md # 第 11 步：工具执行事件与终端显示
│   ├── twelfth-step.md  # 第 12 步：多会话管理（12.1～12.3 已完成）
│   ├── thirteenth-step.md # 第 13 步：通用工具参数与文件操作
│   └── fourteenth-step.md # 第 14 步：多协议分层与 Responses / Messages 适配器
└── src/
    ├── lib.rs       # 公共模块入口，供主程序和测试 crate 使用
    ├── cli.rs       # 终端命令、当前会话及输入输出循环
    ├── config.rs    # 启动时加载可选的 .env
    ├── events.rs    # 工具开始、完成的只读事件
    ├── main.rs      # 程序入口：读取输入、创建 Agent、打印结果
    ├── message.rs   # 消息、角色、工具调用等数据类型
    ├── prompts.rs   # 系统提示词及模型配置标识
    ├── session.rs   # 带版本的本地 JSON 会话存档和完整性校验
    ├── session/store.rs # 独立会话 ID、名称、时间及存储接口
    ├── llm/mod.rs   # 模型接口、假模型与统一入口 Provider
    ├── llm/chat.rs  # Chat Completions 协议适配器
    ├── llm/responses.rs # Responses 协议适配器
    ├── llm/messages.rs  # Messages 协议适配器
    ├── tools.rs     # 6 个工具的注册、JSON 参数检查与执行
    ├── tools/files.rs # 工作目录内的文件操作
    ├── tools/shell.rs # 工作目录内的受控 shell 执行
    └── agent.rs     # 对话历史和模型—工具循环
```

测试独立放在一个 crate 中，目录为：

```text
tests/agent-tests/
├── Cargo.toml       # 测试 package，仅在开发依赖中引用主项目
├── src/lib.rs       # 测试 crate 入口
└── tests/
    ├── agent.rs           # Agent 行为测试
    ├── tools.rs           # 工具注册、shell 与文件读写边界及恢复验证
    ├── session.rs         # 会话文件往返、恢复和损坏存档验证
    ├── events.rs          # 执行事件顺序和结果关联验证
    ├── cli.rs             # 多会话命令流程与上下文隔离验证
    ├── model_interface.rs # 替换模型及历史传递验证
    ├── provider.rs        # 统一入口、中立工具元数据与 AssistantTurn 验证
    ├── chat.rs            # Chat 协议本地 HTTP 线协议验证
    └── protocols.rs       # Responses / Messages 本地 HTTP 线协议验证
```

根目录 Cargo workspace 统一管理主项目和测试 crate。业务实现仍集中在根项目；`src/lib.rs` 使用 `pub mod` 公开模块，`main.rs` 和测试通过 `rust_mini_agent::...` 使用它们。不提前添加配置层、数据库、长期记忆或 Web 服务。

## 按什么顺序手写

| 步骤 | 主要文件 | 写什么 | 完成的标志 | 顺便学习的 Rust 概念 |
| --- | --- | --- | --- | --- |
| 1 | `message.rs`、`main.rs` | `Role`、`Message`，创建并打印对话历史 | 终端能看到一条用户消息、一条助手消息 | `enum`、`struct`、`String`、`Vec`、`Debug` |
| 2 | `llm.rs`、`main.rs` | 按预设顺序回复的 `FakeLlm` | 按调用顺序取出回复；预设耗尽时返回错误 | `impl`、`&mut self`、借用、`Result` |
| 3 | `tools.rs`、`message.rs` | 加法工具、工具调用、调用 ID 和工具结果 | 手动构造请求能算出 `2 + 3 = 5`；非法参数有错误 | 模式匹配、错误处理 |
| 4 | `agent.rs` | 调模型、执行工具、追加消息、继续循环 | 假模型先请求加法，再给最终回答；达到轮数上限能退出 | 所有权、循环、`?` |
| 5 | `llm.rs` | 接入一个支持工具调用的真实模型 API | 真模型自主请求加法，收到结果后回答 | JSON、HTTP、环境变量，按所选客户端引入异步 |
| 6 | `main.rs` | 终端输入和多轮对话 | 能连续提问，并在当前进程里保留上下文 | 标准输入输出、状态管理 |
| 7 | `prompts.rs`、`llm/deepseek.rs` | 集中管理行为提示词，放在请求最前面 | 问候自然、身份按配置回答、工具调用和清空仍正常 | 字符串常量、格式化、请求消息顺序 |
| 8 | `tools.rs`、`llm/deepseek.rs` | 统一注册工具说明与执行函数，增加减法 | 模型按问题选择 add 或 subtract | 函数指针、查找、共享参数类型 |
| 9 | `message.rs`、`agent.rs`、`llm/deepseek.rs` | 一条模型回复携带多个工具请求，逐个执行并关联结果 | 一次提出加法和减法，返回两个结果后汇总回答 | Vec、整批校验、Result 收集、调用 ID |
| 10 | `session.rs`、`message.rs`、`main.rs` | 保存和恢复完整对话历史 | 退出程序后加载存档，仍能继续先前对话 | Serialize、Deserialize、文件读写、消息完整性 |
| 11 | `events.rs`、`agent.rs`、`main.rs` | Agent 发送工具事件，CLI 显示调用过程 | 实时看到工具名、参数、结果及调用 ID | 借用事件、FnMut、闭包和回调 |
| 12 | `session/store.rs`、`main.rs` | 按 ID 保存多会话，再接列表、切换和自动保存 | 12.1～12.3 已完成，重启后可选择会话继续聊天 | 元信息、模块拆分、时间戳与路径校验 |
| 13 | `tools.rs`、`tools/files.rs`、`message.rs` | JSON 参数和结果，增加乘除、时间与文件工具 | 读写修改闭环、工作目录限制、旧存档兼容 | serde_json::Value、泛型反序列化、路径与文件写入 |
| 14 | `message.rs`、`tools.rs`、`llm/*.rs` | 协议中立 IR、工具元数据、统一入口与 Responses / Messages 适配器 | 三家协议都能通过本地 HTTP 测试往返，Agent 循环不变 | 结构体与 trait 对象、不透明状态的存取、协议适配 |
| 15 | `tools.rs`、`tools/shell.rs`、`prompts.rs` | 移除演示用算术/时间工具，加入受控 shell 工具 | 模型能通过 shell 查看时间、列文件、运行脚本，越界命令被拒绝 | 进程、管道、超时与输出上限、环境隔离 |

每一步先完成一个可运行的小闭环，再进入下一步。测试集中写在 `tests/agent-tests/tests/`，通过公开接口验证行为，方便阅读实现时专注业务流程。

## 学习进度与提交方式

- [第 1 步：消息类型](docs/first-step.md)：已验收。
- [第 2 步：假模型](docs/second-step.md)：已验收，已验证顺序回复、耗尽错误，以及 `match` 的成功和错误分支。
- [第 3 步：工具](docs/third-step.md)：3.1、3.2 已验收，工具调用与结果通过 ID 关联。
- [第 4 步：Agent 循环](docs/fourth-step.md)：4.1～4.3 已实现并验收，5 个测试通过；下一步接入真实模型 API。
- [第 5 步：DeepSeek API](docs/fifth-step.md)：5.1～5.3 已完成，18 个离线测试及真实服务验收通过。
- [第 6 步：终端多轮聊天](docs/sixth-step.md)：6.1～6.3 已实现并验收，支持真实多轮聊天和 `/clear` 开始新会话。
- [第 7 步：系统提示词管理](docs/seventh-step.md)：已实现并验收，20 个离线测试通过，真实问候、身份和工具调用已验证。
- [第 8 步：工具注册与选择](docs/eighth-step.md)：已实现并验收，26 个离线测试通过，真实模型正确选择加法和减法。
- [第 9 步：多个工具调用](docs/ninth-step.md)：已实现并验收，31 个离线测试通过，真实模型一次提出两个请求并正确汇总。
- [第 10 步：会话保存与恢复](docs/tenth-step.md)：已实现并验收，41 个离线测试通过，真实重启后恢复上下文已验证。
- [第 11 步：工具执行事件](docs/eleventh-step.md)：已实现并验收，47 个离线测试通过，真实终端显示批量调用过程。
- [第 12 步：多会话管理](docs/twelfth-step.md)：12.1～12.3 已实现并验收，61 个离线测试通过；支持独立存档、终端创建、列表、切换、旧存档导入、自动保存及失败重试。
- [第 13 步：通用工具与文件操作](docs/thirteenth-step.md)：已实现并验收，71 个离线测试通过；默认 10 个工具，文件操作限制在 `workspace/`，存档写入版本 3 并兼容旧版。
- [第 14 步：多协议分层](docs/fourteenth-step.md)：已实现并通过离线验收，85 个测试全绿；`AssistantTurn` 支持文本与工具调用共存，`llm/` 按协议拆分出 Chat / Responses / Messages，`Provider` 统一入口可选协议，存档版本 4 兼容旧版。
- [第 15 步：移除演示工具并加入 shell 工具](docs/fifteenth-step.md)：已实现并通过离线验收；工具从 10 个精简为 5 个文件工具 + 1 个 `shell` 工具，测试与示例全部迁移。

每一步都按「阅读教程 → 手写代码 → 验收 → 同步文档 → 提交 commit」推进。每次提交包含本步实现及相关文档，方便开源读者沿提交历史复现学习过程。教程保留题目和验收要求，完成后补充结果与关键知识点；README 的进度与实际代码保持一致。

提交前运行 `cargo fmt --all`、`cargo check --workspace --all-targets`、`cargo run`、`cargo fmt --all --check` 和 `cargo test --workspace`。具体输出和暂存警告记录在对应步骤文档中。

## 核心循环长什么样

下面是流程草图，不是可直接粘贴的 Rust 实现：

```text
把用户消息加入 history
在最大轮数内重复：
    把 history 和工具描述交给模型
    把模型回复加入 history
    如果没有工具调用：返回最终文本
    否则逐个执行工具：
        把工具结果及对应调用 ID 加入 history
超过最大轮数：返回错误
```

模型负责决定是否调用工具，程序负责执行并回传结果。`FakeLlm` 只是按剧本检查这条链路，真实模型接入后才能验证模型自主选择工具的行为。

## 当前怎么运行

在项目根目录执行：

```sh
cargo run
cargo check --workspace --all-targets
cargo fmt --all --check
cargo test --workspace
```

只执行独立测试 crate：`cargo test -p rust-mini-agent-tests`。workspace 已设置默认成员，在根目录运行 `cargo test` 也会包含它。

将 `.env.example` 复制为 `.env` 并填写 `LLM_PROTOCOL`、`LLM_ENDPOINT`、`LLM_API_KEY`、`LLM_MODEL` 后，直接 `cargo run` 进入多轮聊天。主程序和真实模型示例启动时通过 `dotenvy` 从当前目录或父目录查找 `.env`，已有环境变量优先；没有文件时也可直接使用环境变量，格式错误会明确报告。

启动时创建一个独立的“新会话”并显示 ID，不自动恢复旧会话。支持以下本地命令，均不会发送模型请求：

| 命令 | 功能 |
| --- | --- |
| `/new 学习 Rust` | 创建并切换到指定名称的新会话 |
| `/sessions` | 按更新时间列出存档，`*` 标记当前会话 |
| `/switch <完整ID>` | 恢复指定会话并继续聊天 |
| `/save` | 手动保存或重试保存当前会话到 `.sessions/<id>.json` |
| `/load` | 将 `.sessions/current.json` 导入为新会话并切换，保留旧文件 |
| `/clear` | 创建并切换到空的“新会话”，保留原存档 |
| `/exit` | 退出 |

每轮完整回答后自动保存，成功时静默完成，`/save` 仍可手动触发。自动保存失败会显示原因，保留内存中的历史和未保存标记；新建、切换、导入、清空和 `/exit` 前会重试，仍失败则留在当前会话。EOF（Ctrl-D）也会重试，失败则明确报错退出。模型错误或轮数耗尽时不保存未完成轮次，磁盘保留上次成功保存的完整历史；强制终止可能丢失尚未落盘的内容。

库接口 `session::SessionStore` 支持创建、列出、保存、读取和旧存档导入。会话文件包含名称、Unix 秒级时间戳及明文历史，不保存模型配置和密钥；对话中实际出现的内容会保存。`.sessions/` 已被 Git 忽略。列表读取到损坏的会话 JSON 时会报告文件 ID，修复后可重试；仍可按已知 ID 切换其他完好会话。详见 [第 12 步](docs/twelfth-step.md)。

终端默认显示 `[调用工具]`、`[工具结果]` 或 `[工具失败]`，附带调用 ID。事件在执行时同步通知 CLI，不追加到模型历史或存档。库调用方可继续使用 `run()`，需要观察过程时使用 `run_with_events()`。

不需要密钥的旧演示通过 `cargo run --example offline` 运行。项目使用 `reqwest` 发送 HTTP、`serde` 和 `serde_json` 处理协议数据，Agent 循环由项目自己实现。

助手行为在 `src/prompts.rs` 集中修改，重新编译后生效。适配器每次请求都会在最前面加入系统提示，不写入用户历史，`/clear` 不会移除它。目前没有运行时提示词编辑命令或配置界面。

工具在 `src/tools.rs` 的 `TOOLS` 数组中注册，模型端说明、参数校验和执行分发均来自这份注册表。现在提供：

| 工具 | 功能 |
| --- | --- |
| `list_directory` / `create_directory` | 列目录、创建目录 |
| `read_file` | 读取 UTF-8 文本 |
| `write_file` | 创建新文件，拒绝覆盖已有文件 |
| `edit_file` | 将唯一匹配的旧文本替换为新文本 |
| `shell` | 在 `workspace/` 内执行一条非交互命令，返回 `exit_code` / `stdout` / `stderr` / `timed_out` / `duration_ms`；默认 30 秒超时（可设 `timeout_seconds`，1～120），输出各截断到 16 KiB |

早期教程里的 `add` / `subtract` / `multiply` / `divide` / `current_time` 演示工具已在第 15 步移除，文中保留当时的写法与验收记录。

文件工具与 `shell` 默认在程序工作目录下的 `workspace/` 操作，路径参数相对此目录；首次操作会创建它。文件工具拒绝绝对路径、上级路径及符号链接；单个文件最多 64 KiB，目录列表最多 200 项。`shell` 在子进程的工作目录中执行、屏蔽系统 `SHELL` 改为可用的非交互 shell，不继承 `LLM_API_KEY` 等模型密钥，并拒绝 `sudo`、`su`、`chmod`、通过 `..` 或绝对路径访问工作目录外位置等写法。`workspace/` 已被 Git 忽略。库调用方可以通过 `Agent::with_tools(model, max_rounds, ToolExecutor::new(path))` 指定自己的目录；普通 `Agent::new` 使用默认目录。终端最多 10 次模型调用，适合多步文件任务。

无需密钥的文件演示：`cargo run --example file_tools`，会创建 `workspace/demo-<时间>/note.txt`，依次写入、读取、精确修改并再次读取，并用 `shell` 执行 `date -u`；文件保留供查看。真实终端可输入“请创建 notes 目录，在 notes/hello.txt 写入你好 Rust，再读取，最后把 Rust 改成 Agent 并重新读取”，也可以输入“用 shell 看看现在时间、列一下工作目录”。参数中不用重复写 `workspace/`。

工具参数使用 JSON 对象，成功结果使用 JSON 值，错误仍为字符串；新存档版本为 4，兼容版本 1～3 的旧历史形状与 `[a,b]` 算术参数并在读取时转换，原文件直到下一次保存才升级。旧版程序无法读取新存档，请使用当前版本继续会话。详细类型变化与文件操作边界见 [第 13 步](docs/thirteenth-step.md)，多协议分层见 [第 14 步](docs/fourteenth-step.md)。

模型回复使用 `AssistantTurn { text, tool_calls, provider_state }`，文本与工具调用可共存，可携带一个或多个请求。Agent 在同一轮内按顺序执行整批，再把每个调用 ID 对应的结果交给模型；只有无工具调用且文本非空时才算最终回答。显式执行真实多工具验收：`cargo run --example multi_tools`。

三个协议适配器位于 `src/llm/`，通过 `Provider::chat(endpoint, api_key, model)`、`Provider::responses(...)`、`Provider::messages(...)` 选择，`with_extra_body()` 可补充协议外字段，`build()` 返回 `Box<dyn LanguageModel>` 可直接交给 `Agent::new`。`config::ModelConfig::from_env()` 会把 `LLM_*` 环境变量转成对应适配器；适配器内不包含任何服务商默认配置。Responses / Messages 目前只通过本地模拟 HTTP 测试验证，未发送真实 API 请求。

真实模型示例位于 `examples/chat.rs`，在 `.env` 或环境变量中配置好上面的四项后运行：

```sh
cargo run --example chat -- "请调用加法工具计算 17 + 26"
```

示例会发送真实 API 请求。配置和阅读指引见 [5.2 教程](docs/fifth-step.md)。启动入口先加载 `.env`，模型仍通过环境变量读取配置，API Key 不写入源码。

完整的真实链路验收入口为 `cargo run --example chat_acceptance`，会检查加法工具请求、调用 ID、实际结果和普通问候的直接回答。需要上述四项环境变量；2026-11-12 已通过一次真实服务验收，详情见第五步教程。

从 [第一个练习](docs/first-step.md) 开始。之后可以把你的实现发给我，或让我直接看文件，我们按「一个概念 → 一段代码 → 一个练习 → 一次校验」推进。
