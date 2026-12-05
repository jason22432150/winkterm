//! Bounded text history and SQLite serialization for completed turns.
//! No reasoning or tool events are retained.
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};

pub(crate) const MAX_CONVERSATIONS: usize = 16;
pub(crate) const MAX_HISTORY_JSON: usize = 800_000;
const MAX_TURNS: usize = 16;
pub(crate) const MAX_CONTEXT_BYTES: usize = 128 * 1024;
pub(crate) const MAX_PROMPT_BYTES: usize = 32 * 1024;

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum MessageRole { User, Assistant }

#[derive(Clone, Serialize)]
pub struct ModelMessage {
    pub role: MessageRole,
    pub content: String,
}

impl ModelMessage {
    pub fn user(content: String) -> Self { Self { role: MessageRole::User, content } }
    fn assistant(content: String) -> Self { Self { role: MessageRole::Assistant, content } }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Turn { prompt: String, answer: String }
impl Turn {
    fn bytes(&self) -> usize { self.prompt.len() + self.answer.len() }
}

#[derive(Default)]
pub(crate) struct ChatHistory {
    conversations: HashMap<String, VecDeque<Turn>>,
}

impl ChatHistory {
    pub(crate) fn prepare(&self, id: &str, prompt: &str) -> Result<Vec<ModelMessage>, &'static str> {
        if prompt.trim().is_empty() || prompt.len() > MAX_PROMPT_BYTES {
            return Err("Invalid chat content length");
        }
        let turns = self.conversations.get(id);
        if turns.is_none() && self.conversations.len() >= MAX_CONVERSATIONS {
            return Err("Conversation capacity reached; delete a conversation first");
        }
        let mut budget = MAX_CONTEXT_BYTES - prompt.len();
        let mut selected = Vec::new();
        if let Some(turns) = turns {
            // Retain a contiguous suffix of complete turns, not isolated messages.
            for turn in turns.iter().rev().take(MAX_TURNS) {
                if turn.bytes() > budget { break; }
                budget -= turn.bytes();
                selected.push(turn);
            }
        }
        let mut messages = Vec::with_capacity(selected.len() * 2 + 1);
        for turn in selected.into_iter().rev() {
            messages.push(ModelMessage::user(turn.prompt.clone()));
            messages.push(ModelMessage::assistant(turn.answer.clone()));
        }
        messages.push(ModelMessage::user(prompt.to_owned()));
        Ok(messages)
    }

    pub(crate) fn record(&mut self, id: String, prompt: String, answer: String) {
        if answer.trim().is_empty() { return; }
        let turn = Turn { prompt, answer };
        if turn.bytes() > MAX_CONTEXT_BYTES {
            // Do not silently include a partial assistant answer. Discard
            // the obsolete prefix as well, since the latest turn cannot fit.
            self.conversations.remove(&id);
            return;
        }
        if !self.conversations.contains_key(&id) && self.conversations.len() >= MAX_CONVERSATIONS {
            return;
        }
        let turns = self.conversations.entry(id).or_default();
        let mut bytes: usize = turns.iter().map(Turn::bytes).sum();
        while turns.len() >= MAX_TURNS || bytes + turn.bytes() > MAX_CONTEXT_BYTES {
            let Some(removed) = turns.pop_front() else { break; };
            bytes -= removed.bytes();
        }
        turns.push_back(turn);
    }

    #[cfg(test)]
    pub(crate) fn delete(&mut self, id: &str) { self.conversations.remove(id); }

    pub(crate) fn from_json(id: &str, encoded: &str) -> anyhow::Result<Self> {
        if encoded.len() > MAX_HISTORY_JSON { anyhow::bail!("Stored chat history too large"); }
        let turns: VecDeque<Turn> = serde_json::from_str(encoded)
            .map_err(|_| anyhow::anyhow!("Invalid stored chat history"))?;
        if turns.len() > MAX_TURNS
            || turns.iter().any(|turn| turn.prompt.trim().is_empty()
                || turn.prompt.len() > MAX_PROMPT_BYTES || turn.answer.trim().is_empty())
            || turns.iter().map(Turn::bytes).sum::<usize>() > MAX_CONTEXT_BYTES {
            anyhow::bail!("Invalid stored chat history");
        }
        let mut history = Self::default();
        history.conversations.insert(id.to_owned(), turns);
        Ok(history)
    }

    pub(crate) fn to_json(&self, id: &str) -> anyhow::Result<String> {
        let encoded = match self.conversations.get(id) {
            Some(turns) => serde_json::to_string(turns)?,
            None => "[]".to_owned(),
        };
        if encoded.len() > MAX_HISTORY_JSON { anyhow::bail!("Stored chat history too large"); }
        Ok(encoded)
    }
}

/// Compact first-prompt label, without another model request.
pub(crate) fn initial_title(prompt: &str) -> String {
    let mut title = String::new();
    for word in prompt.split_whitespace() {
        let word: String = word.chars().filter(|c| !c.is_control()).collect();
        if word.is_empty() { continue; }
        if !title.is_empty() { title.push(' '); }
        for ch in word.chars() {
            if title.chars().count() >= 48 || title.len() + ch.len_utf8() > 192 {
                return title.trim_end().to_owned();
            }
            title.push(ch);
        }
    }
    title
}

#[derive(Serialize)]
pub(crate) struct ConversationView {
    pub id: String,
    pub title: String,
    pub messages: Vec<ModelMessage>,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub updated_at: i64,
}

pub(crate) fn conversation_view(id: String, title: String, encoded: &str, updated_at: i64)
    -> anyhow::Result<ConversationView>
{
    let mut history = ChatHistory::from_json(&id, encoded)?;
    let mut messages = Vec::new();
    if let Some(turns) = history.conversations.remove(&id) {
        for turn in turns {
            messages.push(ModelMessage::user(turn.prompt));
            messages.push(ModelMessage::assistant(turn.answer));
        }
    }
    // Legacy UI expects numeric counters. Historical usage is not yet stored.
    Ok(ConversationView { id, title, messages, input_tokens: 0, output_tokens: 0, updated_at })
}

pub(crate) fn validate_messages(messages: &[ModelMessage]) -> Result<(), &'static str> {
    if messages.is_empty() || messages.len() > MAX_TURNS * 2 + 1 || messages.len() % 2 == 0 {
        return Err("Invalid model messages");
    }
    let mut bytes = 0usize;
    for (index, message) in messages.iter().enumerate() {
        let expected = if index % 2 == 0 { MessageRole::User } else { MessageRole::Assistant };
        if message.role != expected || message.content.trim().is_empty()
            || (message.role == MessageRole::User && message.content.len() > MAX_PROMPT_BYTES) {
            return Err("Invalid model messages");
        }
        bytes = bytes.checked_add(message.content.len()).ok_or("Model context too large")?;
        if bytes > MAX_CONTEXT_BYTES { return Err("Model context too large"); }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn initial_title_is_bounded_and_normalized() {
        assert_eq!(initial_title("  Rust\n SSH\t速度  "), "Rust SSH 速度");
        assert_eq!(initial_title(&"中".repeat(100)), "中".repeat(48));
        assert_eq!(initial_title(&"a".repeat(100)), "a".repeat(48));
        assert_eq!(initial_title("a\0b"), "ab");
        assert_eq!(initial_title("   "), "");
    }

    #[test]
    fn turns_are_ordered_and_isolated_by_conversation() {
        let mut h = ChatHistory::default();
        h.record("a".into(), "first".into(), "answer".into());
        assert_eq!(serde_json::to_value(h.prepare("a", "next").unwrap()).unwrap(),
            json!([{"role":"user","content":"first"},{"role":"assistant","content":"answer"},{"role":"user","content":"next"}]));
        assert_eq!(h.prepare("b", "next").unwrap().len(), 1);
        h.delete("a");
        assert_eq!(h.prepare("a", "next").unwrap().len(), 1);
    }

    #[test]
    fn bounds_complete_turns_and_context() {
        let mut h = ChatHistory::default();
        for i in 0..20 {
            h.record("a".into(), format!("prompt-{i}"), "answer".into());
        }
        let messages = h.prepare("a", "next").unwrap();
        assert_eq!(messages.len(), MAX_TURNS * 2 + 1);
        assert_eq!(messages[0].content, "prompt-4");
        assert!(validate_messages(&messages).is_ok());
        h.record("b".into(), "first".into(), "x".repeat(MAX_CONTEXT_BYTES - 5));
        assert_eq!(h.prepare("b", "next").unwrap().len(), 1);
        h.record("b".into(), "first".into(), "x".repeat(MAX_CONTEXT_BYTES));
        assert_eq!(h.prepare("b", "next").unwrap().len(), 1);
    }

    #[test]
    fn conversation_cap_and_invalid_messages() {
        let mut h = ChatHistory::default();
        for i in 0..MAX_CONVERSATIONS {
            h.record(i.to_string(), "first".into(), "answer".into());
        }
        assert!(h.prepare("extra", "next").is_err());
        h.delete("0");
        assert!(h.prepare("extra", "next").is_ok());
        assert!(validate_messages(&[]).is_err());
        assert!(validate_messages(&[ModelMessage::assistant("bad".into())]).is_err());
        assert!(validate_messages(&[ModelMessage::user("x".repeat(MAX_PROMPT_BYTES+1))]).is_err());
    }
}
