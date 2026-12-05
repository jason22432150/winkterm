//! Incremental OpenAI-compatible SSE decoder for text-only chat.
//! Transport code must stop reading on Done/error and cancel on disconnect.
use serde::Deserialize;

const MAX_EVENT: usize = 64 * 1024;
const MAX_STREAM: usize = 8 * 1024 * 1024;

#[derive(Debug, PartialEq, Eq)]
pub enum ModelEvent {
    Text(String),
    Thinking(String),
    Usage { input: u64, output: u64 },
    Finish { truncated: bool },
    Done,
}

#[derive(Deserialize)]
struct Chunk {
    #[serde(default)]
    choices: Vec<Choice>,
    usage: Option<Usage>,
    error: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct Choice {
    index: usize,
    delta: Delta,
    finish_reason: Option<String>,
}

#[derive(Deserialize)]
struct Delta {
    content: Option<String>,
    #[serde(alias = "reasoning")]
    reasoning_content: Option<String>,
    tool_calls: Option<serde_json::Value>,
    function_call: Option<serde_json::Value>,
    refusal: Option<String>,
}

#[derive(Deserialize)]
struct Usage {
    prompt_tokens: u64,
    completion_tokens: u64,
}

/// Accept arbitrary HTTP byte boundaries, including split UTF-8 and CRLF.
/// Deliver events synchronously to a caller-provided bounded consumer.
#[derive(Default)]
pub struct SseDecoder {
    line: Vec<u8>,
    data: Vec<u8>,
    has_data: bool,
    skip_lf: bool,
    total: usize,
    finished_choice: bool,
    done: bool,
    failed: bool,
}

impl SseDecoder {
    pub fn feed(&mut self, bytes: &[u8], mut emit: impl FnMut(ModelEvent) -> Result<(), &'static str>)
        -> Result<(), &'static str> {
        if self.failed { return Err("Model stream already failed"); }
        let result = self.feed_inner(bytes, &mut emit);
        if result.is_err() { self.failed = true; }
        result
    }

    fn feed_inner(&mut self, bytes: &[u8], emit: &mut impl FnMut(ModelEvent) -> Result<(), &'static str>)
        -> Result<(), &'static str> {
        self.total = self.total.checked_add(bytes.len()).ok_or("Model stream limit exceeded")?;
        if self.total > MAX_STREAM { return Err("Model stream limit exceeded"); }
        for &byte in bytes {
            if self.skip_lf {
                self.skip_lf = false;
                if byte == b'\n' { continue; }
            }
            match byte {
                b'\r' | b'\n' => {
                    self.skip_lf = byte == b'\r';
                    self.end_line(emit)?;
                }
                _ => {
                    if self.line.len() >= MAX_EVENT { return Err("Model SSE line too large"); }
                    self.line.push(byte);
                }
            }
        }
        Ok(())
    }

    fn end_line(&mut self, emit: &mut impl FnMut(ModelEvent) -> Result<(), &'static str>)
        -> Result<(), &'static str> {
        if self.line.is_empty() {
            if self.has_data {
                self.has_data = false;
                let data = std::mem::take(&mut self.data);
                self.dispatch(&data, emit)?;
            }
            return Ok(());
        }
        // Comments and other SSE metadata are not model content.
        let line = std::mem::take(&mut self.line);
        let (field, value) = match line.iter().position(|&b| b == b':') {
            Some(pos) => (&line[..pos], &line[pos + 1..]),
            None => (line.as_slice(), &[][..]),
        };
        if field == b"data" {
            let value = value.strip_prefix(b" ").unwrap_or(value);
            let separator = usize::from(self.has_data);
            if value.len() + separator > MAX_EVENT.saturating_sub(self.data.len()) {
                return Err("Model SSE event too large");
            }
            if self.has_data { self.data.push(b'\n'); }
            self.data.extend_from_slice(value);
            self.has_data = true;
        }
        Ok(())
    }

    fn dispatch(&mut self, data: &[u8], emit: &mut impl FnMut(ModelEvent) -> Result<(), &'static str>)
        -> Result<(), &'static str> {
        if self.done { return Err("Unexpected data after model completion"); }
        if data == b"[DONE]" {
            self.done = true;
            return emit(ModelEvent::Done);
        }
        let chunk: Chunk = serde_json::from_slice(data).map_err(|_| "Invalid model stream JSON")?;
        if chunk.error.is_some() { return Err("Model provider returned an error"); }
        if chunk.choices.is_empty() && chunk.usage.is_none() {
            return Err("Invalid model stream chunk");
        }
        if chunk.choices.len() > 1 { return Err("Multiple model choices are not supported"); }
        for choice in chunk.choices {
            if choice.index != 0 || self.finished_choice { return Err("Unexpected model choice"); }
            let delta = choice.delta;
            if delta.tool_calls.is_some() || delta.function_call.is_some() {
                return Err("Model tool calls are not supported in text chat");
            }
            if delta.refusal.is_some_and(|text| !text.is_empty()) {
                return Err("Model declined the request");
            }
            if let Some(text) = delta.reasoning_content.filter(|s| !s.is_empty()) {
                emit(ModelEvent::Thinking(text))?;
            }
            if let Some(text) = delta.content.filter(|s| !s.is_empty()) {
                emit(ModelEvent::Text(text))?;
            }
            if let Some(reason) = choice.finish_reason {
                let truncated = match reason.as_str() {
                    "stop" => false,
                    "length" => true,
                    _ => return Err("Unsupported model finish reason"),
                };
                self.finished_choice = true;
                emit(ModelEvent::Finish { truncated })?;
            }
        }
        if let Some(usage) = chunk.usage {
            emit(ModelEvent::Usage { input: usage.prompt_tokens, output: usage.completion_tokens })?;
        }
        Ok(())
    }

    pub fn is_done(&self) -> bool { self.done && !self.failed }

    /// Never report a dropped HTTP connection as a successful completion.
    pub fn eof(&self) -> Result<(), &'static str> {
        if self.is_done() && self.line.is_empty() && !self.has_data { Ok(()) }
        else { Err("Model stream ended before completion") }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn incremental_utf8_crlf_reasoning_and_usage() {
        let wire = concat!(
            ": keepalive\r\n\r\n",
            "data: {\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\"}}]}\r\n\r\n",
            "data: {\"choices\":[{\"index\":0,\"delta\":{\"reasoning_content\":\"思考\"}}]}\n\n",
            "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"你好\"}}]}\r\r",
            "data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
            "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":12,\"completion_tokens\":3}}\n\n",
            "data: [DONE]\r\n\r\n");
        for size in [1, 2, 7, 1024] {
            let mut decoder = SseDecoder::default();
            let mut events = Vec::new();
            for bytes in wire.as_bytes().chunks(size) {
                decoder.feed(bytes, |e| { events.push(e); Ok(()) }).unwrap();
            }
            assert_eq!(events, vec![ModelEvent::Thinking("思考".into()), ModelEvent::Text("你好".into()),
                ModelEvent::Finish { truncated: false }, ModelEvent::Usage { input: 12, output: 3 }, ModelEvent::Done]);
            assert!(decoder.eof().is_ok());
        }
    }

    #[test]
    fn multiline_data_and_length_limit_signal() {
        let mut decoder = SseDecoder::default();
        let mut events = Vec::new();
        decoder.feed(b"data: {\"choices\":[{\"index\":0,\ndata: \"delta\":{},\"finish_reason\":\"length\"}]}\n\ndata: [DONE]\n\n",
            |e| { events.push(e); Ok(()) }).unwrap();
        assert_eq!(events, vec![ModelEvent::Finish { truncated: true }, ModelEvent::Done]);
        assert!(decoder.eof().is_ok());
    }

    #[test]
    fn malformed_error_tool_and_truncated_streams_fail() {
        for wire in [
            "data: invalid\n\n",
            "data: {\"error\":{\"message\":\"private provider error\"}}\n\n",
            "data: {\"choices\":[{\"index\":0,\"delta\":{\"tool_calls\":[{}]}}]}\n\n",
            "data: {\"choices\":[{\"index\":1,\"delta\":{}}]}\n\n",
            "data: [DONE]\n\ndata: [DONE]\n\n",
        ] {
            let mut decoder = SseDecoder::default();
            assert!(decoder.feed(wire.as_bytes(), |_| Ok(())).is_err());
            assert!(!decoder.is_done());
            assert!(decoder.eof().is_err());
        }
        let mut decoder = SseDecoder::default();
        decoder.feed(b"data: [DONE]\n", |_| Ok(())).unwrap();
        assert!(decoder.eof().is_err());
    }

    #[test]
    fn bounds_lines_events_and_total_bytes() {
        let mut decoder = SseDecoder::default();
        assert!(decoder.feed(&vec![b'x'; MAX_EVENT + 1], |_| Ok(())).is_err());
        let mut decoder = SseDecoder::default();
        let mut line = b"data: ".to_vec();
        line.extend(std::iter::repeat_n(b'x', MAX_EVENT / 2));
        line.push(b'\n');
        decoder.feed(&line, |_| Ok(())).unwrap();
        assert!(decoder.feed(&line, |_| Ok(())).is_err());
        let mut decoder = SseDecoder::default();
        assert!(decoder.feed(&vec![b'\n'; MAX_STREAM + 1], |_| Ok(())).is_err());
    }

    #[test]
    fn consumer_cancellation_stops_decoding() {
        let mut decoder = SseDecoder::default();
        let error = decoder.feed(b"data: [DONE]\n\n", |_| Err("Cancelled"));
        assert_eq!(error, Err("Cancelled"));
        assert!(!decoder.is_done());
    }
}

#[cfg(test)]
mod exact_event_bound {
    use super::*;
    #[test]
    fn empty_multiline_data_cannot_exceed_event_budget() {
        let mut decoder = SseDecoder { data: vec![b'x'; MAX_EVENT], has_data:true, ..SseDecoder::default() };
        assert_eq!(decoder.feed(b"data:\n", |_| Ok(())), Err("Model SSE event too large"));
    }
}
