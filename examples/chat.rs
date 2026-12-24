//! 手动运行：cargo run --example chat -- "请调用加法工具计算 17 + 26"
//! 连接参数来自环境变量：LLM_PROTOCOL、LLM_ENDPOINT、LLM_API_KEY、LLM_MODEL。

use rust_mini_agent::{agent::Agent, config};

fn run() -> Result<(), String> {
    config::load_env()?;
    let prompt = std::env::args().skip(1).collect::<Vec<_>>().join(" ");
    if prompt.trim().is_empty() {
        return Err(
            "请提供问题，例如 cargo run --example chat -- \"请调用加法工具计算 17 + 26\"".into(),
        );
    }
    let model = config::ModelConfig::from_env()?.build()?;
    let mut agent = Agent::new(model, 5);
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
