use my_agent::agent::run_agent;
use my_agent::config::Config;
use my_agent::llm::OpenAiCompatibleClient;
use my_agent::log::{LogSink, session_id, session_log_path};
use std::path::Path;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let config: Config = Config::from_env()?;
    println!("LLM config : {:?}", config);

    let log_id = session_id();
    let mut client = OpenAiCompatibleClient::new(&log_id, &config)?;

    let log_path = session_log_path(&log_id);
    let logger_config = LogSink::File(&log_path);
    check_new(&mut client, &logger_config, &config.sandbox_root).await?;

    Ok(())
}

async fn check_new(
    client: &mut OpenAiCompatibleClient,
    logger_config: &LogSink<'_>,
    sandbox_root: &Path,
) -> anyhow::Result<()> {
    let task = "在沙箱下新建一个 rust 项目 newproj（目录已存在就复用它），实现一个命令行工具：从命令行参数读入逗号分隔的整数，输出总和、平均值、中位数。再写 3 个单元测试（分别覆盖总和、平均值、空输入的处理），让 cargo test 全部通过。不允许引入任何第三方依赖（不要联网）。临时文件放 tmp/。";
    // let task = "查看并尝试修复沙箱下的my_api文件夹内的rust错误,临时文件请放在沙箱下的tmp文件夹内。可以使用“cargo check --message-format=short”命令减少输出。";
    let report = run_agent(client, task, 50, logger_config, sandbox_root).await?;
    println!(
        "{} 步 / {} 次工具调用",
        report.steps, report.tool_calls_executed
    );
    Ok(())
}
