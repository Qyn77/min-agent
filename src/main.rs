mod agent;
mod llm;
mod message;
mod tools;

use message::{Message, Role};

fn main() {
    println!("Rust Agent 学习骨架已就绪，从 README.md 的第 1 步开始。");
    let history: Vec<Message> = vec![
        Message {
            role: Role::User,
            content: String::from("你好"),
        },
        Message {
            role: Role::Assistant,
            content: String::from("你好，我是助手"),
        },
    ];
    println!("对话内容：{:?}", history);
}
