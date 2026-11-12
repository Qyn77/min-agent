use std::io::{self, Write};

use rust_mini_agent::{agent::Agent, events::AgentEvent, llm::DeepSeekLlm, session};

fn run() -> Result<(), String> {
    rust_mini_agent::config::load_env()?;
    // Agent 在循环外创建，连续输入共用同一份对话历史。
    let mut agent = Agent::new(DeepSeekLlm::from_env()?, 5);
    println!("DeepSeek 终端聊天：/save 保存，/load 恢复，/clear 新会话，/exit 或 Ctrl-D 退出。");

    loop {
        print!("你：");
        io::stdout().flush().map_err(|error| error.to_string())?;

        let mut input = String::new();
        let bytes = io::stdin()
            .read_line(&mut input)
            .map_err(|error| error.to_string())?;
        if bytes == 0 {
            println!();
            break;
        }

        let text = input.trim();
        if text.is_empty() {
            continue;
        }
        if text == "/exit" {
            break;
        }
        if text == "/clear" {
            // 新实例没有旧历史；命令只在本地处理，不交给模型。
            agent = Agent::new(DeepSeekLlm::from_env()?, 5);
            println!("已开始新会话。");
            continue;
        }
        if text == "/save" {
            match session::save(session::DEFAULT_PATH, agent.history()) {
                Ok(()) => println!(
                    "会话已保存到 {}。再次 /save 会覆盖该存档。",
                    session::DEFAULT_PATH
                ),
                Err(error) => eprintln!("保存失败：{error}"),
            }
            continue;
        }
        if text == "/load" {
            let restored = session::load(session::DEFAULT_PATH)
                .and_then(|history| agent.restore_history(history));
            match restored {
                Ok(()) => println!(
                    "会话已恢复，替换了当前历史（{} 条记录）。",
                    agent.history().len()
                ),
                Err(error) => eprintln!("恢复失败，当前历史未改变：{error}"),
            }
            continue;
        }

        // 请求失败则退出，避免继续使用可能未完成的工具交互历史。
        let answer = agent.run_with_events(text.to_string(), |event| match event {
            AgentEvent::ToolStarted(call) => {
                println!(
                    "[调用工具] {} {:?}（ID：{}）",
                    call.name, call.args, call.id
                );
            }
            AgentEvent::ToolFinished(result) => match &result.outcome {
                Ok(value) => println!("[工具结果] {}（ID：{}）", value, result.call_id),
                Err(error) => println!("[工具失败] {}（ID：{}）", error, result.call_id),
            },
        })?;
        println!("助手：{answer}");
    }

    Ok(())
}

fn main() {
    if let Err(error) = run() {
        eprintln!("会话已结束：{error}");
        std::process::exit(1);
    }
}
