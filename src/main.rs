use rust_mini_agent::{agent::Agent, cli, llm::DeepSeekLlm, session::SessionStore};
use std::io;

fn run() -> Result<(), String> {
    rust_mini_agent::config::load_env()?;
    let agent = Agent::new(DeepSeekLlm::from_env()?, 5);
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
