use rust_mini_agent::{agent::Agent, cli, config, session::SessionStore};
use std::io;

fn run() -> Result<(), String> {
    config::load_env()?;
    // 协议、端点、密钥与模型名全部来自上层配置，适配器本身不绑定服务商。
    let model = config::ModelConfig::from_env()?.build()?;
    // 文件任务可能连续经历建目录、写入、读取和修改，预留更多模型轮次。
    let agent = Agent::new(model, 10);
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
