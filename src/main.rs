use rust_mini_agent::{agent::Agent, cli, llm::DeepSeekLlm, session::SessionStore};
use std::io;

fn run() -> Result<(), String> {
    rust_mini_agent::config::load_env()?;
    // 文件任务可能连续经历建目录、写入、读取和修改，预留更多模型轮次。
    let agent = Agent::new(DeepSeekLlm::from_env()?, 10);
    cli::run_chat(
        io::stdin().lock(),
        io::stdout().lock(),
        agent,
        SessionStore::new(".sessions"),
    )
}

fn main() {
    if let Err(error) = run() {
        eprintln!("会话已结束：{error}");
        std::process::exit(1);
    }
}
