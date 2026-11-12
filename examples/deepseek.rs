//! 手动运行：cargo run --example deepseek -- "请调用加法工具计算 17 + 26"

use rust_mini_agent::{agent::Agent, llm::DeepSeekLlm};

fn run() -> Result<(), String> {
    rust_mini_agent::config::load_env()?;
    let prompt = std::env::args().skip(1).collect::<Vec<_>>().join(" ");
    if prompt.trim().is_empty() {
        return Err(
            "请提供问题，例如 cargo run --example deepseek -- \"请调用加法工具计算 17 + 26\""
                .into(),
        );
    }
    let mut agent = Agent::new(DeepSeekLlm::from_env()?, 5);
    let answer = agent.run(prompt);
    println!("本次历史：{:#?}", agent.history());
    println!("最终回答：{}", answer?);
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        eprintln!("错误：{error}");
        std::process::exit(1);
    }
}
