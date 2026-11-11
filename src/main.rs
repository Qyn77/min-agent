mod agent;
mod llm;
mod message;
mod tools;

use llm::FakeLlm;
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

    let responses: Vec<Message> = vec![
        Message {
            role: Role::Assistant,
            content: String::from("第一条回复"),
        },
        Message {
            role: Role::Assistant,
            content: String::from("第二条回复"),
        },
        Message {
            role: Role::Assistant,
            content: String::from("第三条回复"),
        },
    ];

    let mut llm = FakeLlm::new(responses);
    println!("模型回复：{:?}", llm.chat());
    match llm.chat() {
        Ok(msg) => println!("模型回复：{:?}", msg),
        Err(e) => println!("错误：{:?}", e),
    }
    println!("模型回复：{:?}", llm.chat());
    match llm.chat() {
        Ok(msg) => println!("模型回复：{:?}", msg),
        Err(e) => println!("错误: {:?}", e),
    }
}
