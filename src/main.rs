use std::io::{self, Write};

fn main() -> io::Result<()> {
    println!("终端输入练习：输入内容后回车，输入 /exit 或按 Ctrl-D 退出。");

    loop {
        print!("你：");
        io::stdout().flush()?;

        let mut input = String::new();
        let bytes = io::stdin().read_line(&mut input)?;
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

        println!("收到：{text}");
    }

    Ok(())
}
