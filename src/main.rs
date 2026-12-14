use std::io::Write;

use my_agent::{
    agent::Agent,
    config::Config,
    llm::OpenAiCompatibleClient,
    log::{LogSink, session_id, session_log_path},
};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let config: Config = Config::from_env()?;
    println!("LLM config : {:?}", config);

    let log_id = session_id();
    let mut client = OpenAiCompatibleClient::new(&log_id, &config)?;
    let mut agent = Agent::new(&mut client, &config.sandbox_root)?;

    let log_path = session_log_path(&log_id);
    let logger_config = LogSink::File(&log_path);

    const MAX_STEPS: usize = 50;

    repl(&mut agent, &logger_config, MAX_STEPS).await
}

async fn repl(
    agent: &mut Agent<'_, OpenAiCompatibleClient>,
    sink: &LogSink<'_>,
    max_steps: usize,
) -> anyhow::Result<()> {
    let mut last_cmd: Option<String> = None;

    loop {
        let command = tokio::task::spawn_blocking(read_blocking).await??;

        match command.as_deref() {
            Some("") => println!("Please Input Your Task"),
            None => break,
            Some(line) => {
                let Some(cmd) = line.strip_prefix('/') else {
                    last_cmd = command.clone();
                    match agent.run(line, max_steps, sink).await {
                        Ok(r) => println!("{}", r.total_info()),
                        Err(e) => eprintln!("Error: {e:#}"),
                    };
                    continue;
                };

                match cmd.to_ascii_lowercase().as_str() {
                    "q" | "quit" | "exit" => break,
                    "reset" => {
                        agent.reset();
                        println!("[历史已清空]");
                    }
                    "retry" => match last_cmd.as_deref() {
                        None | Some("") => println!("No Last Task!"),
                        Some(last) => match agent.run(last, max_steps, sink).await {
                            Ok(r) => println!("{}", r.total_info()),
                            Err(e) => eprintln!("Error: {e:#}"),
                        },
                    },
                    other => println!("未知命令 /{other}"),
                }
            }
        };
    }

    Ok(())
}

fn read_blocking() -> anyhow::Result<Option<String>> {
    print!("> ");
    std::io::stdout().flush()?;
    let mut s = String::new();
    if std::io::stdin().read_line(&mut s)? == 0 {
        Ok(None)
    } else {
        Ok(Some(s.trim().to_string()))
    }
}
