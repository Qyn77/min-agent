mod agent;
mod llm;
mod message;
mod tools;

use llm::FakeLlm;
use message::{Message, Role};
use tools::execute;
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

    match execute("add", &[0, 1]) {
        Ok(msg) => println!("工具调用结果为：{:?}", msg),
        Err(e) => println!("出错了：{:?}", e),
    }
    match execute("add", &[2, 3]) {
        Ok(msg) => println!("工具调用结果为：{:?}", msg), // 预期: Ok(5)
        Err(e) => println!("出错了：{:?}", e),
    }

    match execute("add", &[-2, 3]) {
        Ok(msg) => println!("工具调用结果为：{:?}", msg), // 预期: Ok(1)
        Err(e) => println!("出错了：{:?}", e),
    }

    match execute("unknown", &[2, 3]) {
        Ok(msg) => println!("工具调用结果为：{:?}", msg), // 预期: 未知工具错误
        Err(e) => println!("出错了：{:?}", e),
    }

    match execute("add", &[2]) {
        Ok(msg) => println!("工具调用结果为：{:?}", msg), // 预期: 参数数量错误
        Err(e) => println!("出错了：{:?}", e),
    }

    match execute("add", &[]) {
        Ok(msg) => println!("工具调用结果为：{:?}", msg), // 预期: 参数数量错误，无越界 panic
        Err(e) => println!("出错了：{:?}", e),
    }

    match execute("add", &[2, 3, 4]) {
        Ok(msg) => println!("工具调用结果为：{:?}", msg), // 预期: 参数数量错误
        Err(e) => println!("出错了：{:?}", e),
    }

    match execute("add", &[i64::MAX, 1]) {
        Ok(msg) => println!("工具调用结果为：{:?}", msg), // 预期: 溢出错误，无 panic
        Err(e) => println!("出错了：{:?}", e),
    }
}
