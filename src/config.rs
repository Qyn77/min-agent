//! 程序启动时加载可选的本地配置，已有环境变量优先。

pub fn load_env() -> Result<(), String> {
    match dotenvy::dotenv() {
        Ok(_) => Ok(()),
        Err(dotenvy::Error::Io(error)) if error.kind() == std::io::ErrorKind::NotFound => {
            // 没有 .env 时仍可直接使用操作系统环境变量。
            Ok(())
        }
        // 解析错误可能包含配置原文，不直接显示底层错误。
        Err(_) => Err("无法加载 .env，请检查文件权限和配置格式".into()),
    }
}
