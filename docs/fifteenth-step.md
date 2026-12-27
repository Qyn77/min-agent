# 第 15 步：移除演示工具并加入 shell 工具

前置条件：完成 [第 14 步](fourteenth-step.md)。本步已实现并通过离线验收。目标是把早期教程里只为演示协议而存在的工具清理掉，让 Agent 真正能干活——至少能运行命令。

## 15.1：为什么移除演示工具

第 3～13 步的 `add`、`subtract`、`multiply`、`divide`、`current_time` 是为了说明「工具调用怎么表达」而写的：参数是整数、结果是一个数、没有副作用。它们很好教，但对真实任务没有价值，而且每个模型请求都要把这些 schema 一起发过去，白占上下文。

真正有用的基础能力是两件事：

- **文件**：列目录、读、写、精确修改——第 13 步已经做好，保留；
- **命令**：查看时间、列文件、跑脚本、组合多个操作——缺的就是这个。

所以本步做减法加加法：**删掉 5 个演示工具，加 1 个 `shell` 工具**，最终 6 个工具：

| 工具 | 说明 |
| --- | --- |
| `list_directory` / `create_directory` | 列目录、创建目录 |
| `read_file` / `write_file` / `edit_file` | 读、新建、精确修改 UTF-8 文本，路径限制在 `workspace/` |
| `shell` | 在 `workspace/` 内执行一条非交互命令 |

`tools::TOOLS` 注册表结构没有变化，`metadata()` / `definitions()` 自动反映新集合。被删工具的参数结构体（`BinaryArguments`、`EmptyArguments`）和 `add/subtract/multiply/divide` 辅助函数一并移除。

**兼容性说明**：旧会话存档里可能还有调用 `add` 的历史。`validate_history` 和读取都不要求工具仍然存在，恢复后继续对话时，模型会看到这些历史调用和结果，但不会再有机会调用已删除的工具；新请求里也不再发送它们的 schema。旧存档仍可正常加载与继续。

## 15.2：shell 工具怎么设计

新增 `src/tools/shell.rs`，参数只有一个必填 `command` 和一个可选 `timeout_seconds`：

```json
{"command": "date -u && ls -la", "timeout_seconds": 10}
```

实现要点：

- **工作目录**：子进程的 `current_dir` 设为 `workspace/`，并把 `PWD`、`HOME` 指向它。根目录是符号链接时直接拒绝（与文件工具一致）。
- **非交互**：`stdin` 设为空设备，读输入的命令会立刻返回而不是挂住；shell 用 `SHELL` 环境变量（若指向有效文件），否则退回 `/bin/sh`。
- **超时**：默认 30 秒，可传 `1～120`。用 `try_wait` 轮询，超时后 `kill` 并返回 `timed_out: true`、`exit_code: null`，让模型知道是超时而不是命令失败。
- **输出上限**：标准输出与标准错误各保留前 16 KiB；超出的部分仍然从管道读掉（只是不保存），避免子进程因管道写满而卡死。输出按 UTF-8 有损解码。
- **结果结构**：`{exit_code, timed_out, stdout, stderr, duration_ms}` 的 JSON。
- **环境隔离**：主动移除 `LLM_API_KEY`、`LLM_EXTRA_BODY`、`DEEPSEEK_API_KEY`、`OPENAI_API_KEY`、`ANTHROPIC_API_KEY`，避免命令输出把密钥带进对话历史。
- **基本拦截**：`validate_command` 拒绝空命令、超长命令、`sudo` / `su` / `chmod` / `chown` / `mkfs` / `shutdown` / `reboot`、含 `..` 片段、向 `/etc/` 写入、以及引用工作目录外绝对路径的 token（`/dev/null` 与 `/bin/` 前缀除外）。

必须说清楚的边界：**这不是安全沙箱**。文件工具是路径级检查，`shell` 只是「工作目录 + 几个明显危险模式的拦截」。真实的命令仍能通过 shell 的能力做很多事（例如 `ln -s`、`python -c`），所以这个工具适合本机学习与个人使用；如果要用于不受信任的模型输出，应该放进容器或受限用户下运行。这一点也写进了工具说明，让模型知道边界在哪。

## 15.3：系统提示词同步

`src/prompts.rs` 删掉了「需要计算整数四则运算或查询时间时……」那段，改为描述 shell：

> shell 工具在该工作目录内执行一条非交互命令，返回退出码、标准输出和标准错误，默认 30 秒超时、输出各截断到 16 KiB。适合查看时间、列出目录、运行脚本或组合命令；不要用 shell 访问工作目录之外的路径，也不要把 ../ 或绝对路径塞进命令。

文件工具的说明保持不变。

## 15.4：测试与示例迁移

所有测试都按「新工具能覆盖同样行为」改写，没有删减覆盖面：

| 文件 | 变化 |
| --- | --- |
| `tests/tools.rs` | 总览改为 6 个工具；删除算术/时间用例；新增 5 个 shell 用例：退出码/标准输出/标准错误/工作目录、超时与危险命令拦截、输出截断、不继承密钥、参数校验；新增「演示工具已不再注册」断言 |
| `tests/agent.rs`、`events.rs`、`model_interface.rs` | 用 `write_file` / `create_directory` 组合替换 `add` / `subtract` 的调用与断言 |
| `tests/cli.rs` | 自动保存用例改为 `create_directory` + `unknown` 一批 |
| `tests/chat.rs`、`protocols.rs` | HTTP 往返用例改用文件工具，混合响应、并行调用、整批校验的断言保持等价 |
| `tests/session.rs` | 历史构造改用文件工具；旧版 `[a,b]` 参数兼容改用显式写出的旧存档 JSON 覆盖（其中仍记有已移除的 `add` 调用），旧存档读取能力不丢 |
| `tests/provider.rs` | 工具元数据数量从 10 改为 6 |

示例同步：`offline.rs` 改为写文件 + `shell cat/date`；`file_tools.rs` 的 `current_time` 换成 `shell date -u`；`multi_tools.rs` 改为同时创建两个目录；`chat_acceptance.rs` 改为要求模型调用 `create_directory`。

真实验收时终端输入可以是：

```text
用 shell 看看现在时间和工作目录里有什么，把结果告诉我
```

预期模型调用 `shell` 两次（或一条组合命令），返回 `date -u` 与 `ls -la` 的输出，再汇总回答。

## 15.5：怎样体验

无需密钥：

```sh
cargo test --workspace
cargo run --example offline
cargo run --example file_tools
```

真实模型（先按第 14 步配置好 `LLM_*`）：

```sh
cargo run
你：用 shell 看看现在的时间和当前目录，然后建一个 demo 目录并在里面写 hello.txt
```

## 验收记录

`cargo test --workspace` 共 **88 个测试**通过（工具测试 14 个，其中新增 5 个 shell 用例与 1 个演示工具移除断言）。`cargo check --workspace --all-targets`、`cargo fmt --all --check`、`cargo clippy --workspace --all-targets` 和 `cargo run --example offline` 均通过。

推荐阅读顺序：`tools.rs` 的 `TOOLS` → `tools/shell.rs` 的 `validate_command` → `shell()` 的超时轮询与 `read_limited` → `prompts.rs` → `tests/tools.rs` 的 shell 用例。
