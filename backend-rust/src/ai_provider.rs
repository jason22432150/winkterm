//! A small explicit provider dispatch. No dynamic client-supplied URLs.
use crate::{ai_anthropic::AnthropicClient, ai_history::ModelMessage, ai_http::OpenAiClient, ai_ollama::OllamaClient, ai_sse::ModelEvent};
use std::future::Future;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProviderKind { OpenAiCompatible, Ollama, Anthropic }

impl ProviderKind {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::OpenAiCompatible => "openai",
            Self::Ollama => "ollama",
            Self::Anthropic => "anthropic",
        }
    }

    pub fn parse(value: &str) -> Result<Self, &'static str> {
        match value {
            "openai" | "openai-compatible" | "custom" => Ok(Self::OpenAiCompatible),
            "ollama" => Ok(Self::Ollama),
            "anthropic" => Ok(Self::Anthropic),
            _ => Err("Unsupported WINKTERM_AI_PROVIDER"),
        }
    }
}

pub enum ModelClient {
    OpenAi(OpenAiClient),
    Ollama(OllamaClient),
    Anthropic(AnthropicClient),
}

impl ModelClient {
    pub fn new(kind: ProviderKind, base: &str, key: Option<&str>) -> Result<Self, &'static str> {
        match kind {
            ProviderKind::OpenAiCompatible => Ok(Self::OpenAi(OpenAiClient::new(base, key)?)),
            ProviderKind::Ollama => Ok(Self::Ollama(OllamaClient::new(base, key)?)),
            ProviderKind::Anthropic => Ok(Self::Anthropic(AnthropicClient::new(base, key)?)),
        }
    }

    /// OpenAI-compatible and native Ollama implement opt-in proposals.
    pub async fn propose_terminal_tool(&self, model: &str, messages: &[ModelMessage])
        -> Result<crate::ai_tool::ToolReply, &'static str>
    {
        match self {
            Self::OpenAi(client) => client.propose_terminal_tool(model, messages).await,
            Self::Ollama(client) => client.propose_terminal_tool(model, messages).await,
            Self::Anthropic(_) => Err("Terminal tools are not supported by this provider"),
        }
    }

    pub async fn stream_messages_async<F, Fut>(&self, model: &str, messages: &[ModelMessage], emit: F)
        -> Result<(), &'static str>
    where F: FnMut(ModelEvent) -> Fut,
          Fut: Future<Output = Result<(), &'static str>>,
    {
        match self {
            Self::OpenAi(client) => client.stream_messages_async(model, messages, emit).await,
            Self::Ollama(client) => client.stream_messages_async(model, messages, emit).await,
            Self::Anthropic(client) => client.stream_messages_async(model, messages, emit).await,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn explicit_provider_selection() {
        assert_eq!(ProviderKind::parse("openai"), Ok(ProviderKind::OpenAiCompatible));
        assert_eq!(ProviderKind::parse("openai-compatible"), Ok(ProviderKind::OpenAiCompatible));
        assert_eq!(ProviderKind::parse("ollama"), Ok(ProviderKind::Ollama));
        assert_eq!(ProviderKind::parse("anthropic"), Ok(ProviderKind::Anthropic));
        assert!(ProviderKind::parse("unknown").is_err());
        assert!(ProviderKind::parse("").is_err());
    }
}
