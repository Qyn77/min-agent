//! 无需 API Key：cargo run --example file_tools
//! 在 workspace/demo-<时间>/ 中创建演示文件，保留供阅读。
use rust_mini_agent::tools::ToolExecutor;
use serde_json::json;
use std::time::{SystemTime, UNIX_EPOCH};

fn run() -> Result<(), String> {
    let tools = ToolExecutor::default();
    let folder = format!(
        "demo-{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| "系统时间无效")?
            .as_nanos()
    );
    let path = format!("{folder}/note.txt");
    for (name, args) in [
        ("create_directory", json!({"path":folder})),
        ("write_file", json!({"path":path,"content":"你好 Rust\n"})),
        ("read_file", json!({"path":path})),
        (
            "edit_file",
            json!({"path":path,"old_text":"Rust","new_text":"Agent"}),
        ),
        ("read_file", json!({"path":path})),
        ("list_directory", json!({"path":folder})),
        ("shell", json!({"command":"date -u"})),
    ] {
        println!("{name}: {}", tools.execute(name, &args)?);
    }
    println!("演示文件保留在 workspace/{path}");
    Ok(())
}
fn main() {
    if let Err(error) = run() {
        eprintln!("文件工具演示失败：{error}");
        std::process::exit(1);
    }
}
