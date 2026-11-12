use std::io::{self, Write};

use codex_rust::{agent::Agent, llm::DeepSeekLlm};

fn run() -> Result<(), String> {
    codex_rust::config::load_env()?;
    // Agent 在循环外创建，连续输入共用同一份对话历史。
    let mut agent = Agent::new(DeepSeekLlm::from_env()?, 5);
    println!("DeepSeek 终端聊天：输入问题后回车，/clear 开始新会话，/exit 或 Ctrl-D 退出。");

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

        // 请求失败则退出，避免继续使用可能未完成的工具交互历史。
        let answer = agent.run(text.to_string())?;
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
