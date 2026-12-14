use std::fmt::Debug;

use crate::{
    config::Config,
    model::{ChatRequest, ChatResponse, Message, WireTool},
};

pub struct OpenAiCompatibleClient {
    pub session_id: String,
    chat_url: String,
    default_model: String,
    api_key: String,
    client: reqwest::Client,
}

impl Debug for OpenAiCompatibleClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OpenAiCompatibleClient")
            .field("session_id", &self.session_id)
            .field("chat_url", &self.chat_url)
            .field("default_model", &self.default_model)
            .field("api_key", &"***")
            .field("client", &"<reqwest::Client>")
            .finish()
    }
}

impl OpenAiCompatibleClient {
    pub fn new(session_id: &str, config: &Config) -> anyhow::Result<Self> {
        Ok(Self {
            session_id: session_id.to_string(),
            chat_url: format!("{}/chat/completions", config.llm_base_url),
            default_model: config.llm_model.to_string(),
            api_key: config.llm_api_key.to_string(),
            client: reqwest::Client::builder()
                .user_agent("my-coding-agent/0.1")
                .default_headers({
                    let mut h = reqwest::header::HeaderMap::new();
                    h.insert("x-opencode-session", session_id.parse()?);
                    h
                })
                .build()?,
        })
    }
}

pub trait LlmClient {
    fn chat(
        &mut self,
        messages: &[Message],
        tools: &[WireTool],
    ) -> impl Future<Output = anyhow::Result<ChatResponse>> + Send;
}

impl LlmClient for OpenAiCompatibleClient {
    async fn chat(
        &mut self,
        messages: &[Message],
        tools: &[WireTool],
    ) -> anyhow::Result<ChatResponse> {
        let chat_request = ChatRequest {
            model: &self.default_model,
            messages,
            tools,
            tool_choice: "auto",
            parallel_tool_calls: false,
        };

        let resp = self
            .client
            .post(&self.chat_url)
            .bearer_auth(&self.api_key)
            .json(&chat_request)
            .send()
            .await?;

        let status = resp.status();
        let body = resp.text().await?;

        if !status.is_success() {
            return Err(anyhow::anyhow!(
                "status is {:?}\nbody is {}\n",
                status,
                body
            ));
        }

        let chat_response: ChatResponse = serde_json::from_str(&body)?;
        Ok(chat_response)
    }
}
