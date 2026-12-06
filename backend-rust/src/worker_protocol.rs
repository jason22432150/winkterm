//! Bounded Agent Worker Protocol v1 framing and inbound validation.
//!
//! Wire format: 4-byte unsigned big-endian JSON payload length followed by
//! exactly that many UTF-8 JSON bytes. The decoder is incremental and keeps
//! at most MAX_FRAME_BYTES + 4 bytes of incomplete frame state.

use serde::Deserialize;
use serde_json::Value;
use std::fmt;

pub const PROTOCOL_NAME: &str = "winkterm.agent-worker";
pub const PROTOCOL_VERSION: u16 = 1;
pub const MAX_FRAME_BYTES: usize = 1024 * 1024;
pub const MAX_READ_CHUNK_BYTES: usize = 64 * 1024;
const HEADER_BYTES: usize = 4;
const MAX_IDENTIFIER_BYTES: usize = 128;
const MAX_TIMESTAMP_BYTES: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProtocolError {
    ReadChunkTooLarge,
    FrameTooLarge { declared: usize, maximum: usize },
    EmptyFrame,
    InvalidJson,
    InvalidEnvelope(&'static str),
    UnsupportedProtocol,
    UnsupportedVersion(u16),
    UnsupportedKind,
    InvalidIdentifier,
    InvalidTimestamp,
    SequenceMismatch { expected: u64, received: u64 },
    ControllerOnlyEvent,
    UnsupportedWorkerEvent,
    UnexpectedWorkerCommand,
    TruncatedFrame,
}

impl fmt::Display for ProtocolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ReadChunkTooLarge => write!(f, "protocol read chunk exceeds limit"),
            Self::FrameTooLarge { declared, maximum } => write!(f, "protocol frame too large: {declared} > {maximum}"),
            Self::EmptyFrame => write!(f, "empty protocol frame"),
            Self::InvalidJson => write!(f, "invalid protocol JSON"),
            Self::InvalidEnvelope(message) => write!(f, "invalid protocol envelope: {message}"),
            Self::UnsupportedProtocol => write!(f, "unsupported protocol identifier"),
            Self::UnsupportedVersion(version) => write!(f, "unsupported protocol version: {version}"),
            Self::UnsupportedKind => write!(f, "unsupported protocol message kind"),
            Self::InvalidIdentifier => write!(f, "invalid protocol identifier"),
            Self::InvalidTimestamp => write!(f, "invalid protocol timestamp"),
            Self::SequenceMismatch { expected, received } => write!(f, "protocol sequence mismatch: expected {expected}, received {received}"),
            Self::ControllerOnlyEvent => write!(f, "worker attempted to send a controller-only event"),
            Self::UnsupportedWorkerEvent => write!(f, "unsupported worker event"),
            Self::UnexpectedWorkerCommand => write!(f, "worker sent a controller-only command"),
            Self::TruncatedFrame => write!(f, "EOF inside protocol frame"),
        }
    }
}

impl std::error::Error for ProtocolError {}

#[derive(Debug, Default)]
pub struct FrameDecoder {
    pending: Vec<u8>,
    expected_payload: Option<usize>,
}

impl FrameDecoder {
    pub fn new() -> Self { Self::default() }
    pub fn buffered_len(&self) -> usize { self.pending.len() }

    pub fn feed(&mut self, input: &[u8]) -> Result<Vec<Vec<u8>>, ProtocolError> {
        if input.len() > MAX_READ_CHUNK_BYTES {
            return Err(ProtocolError::ReadChunkTooLarge);
        }
        let mut output = Vec::new();
        let mut offset = 0;

        while offset < input.len() {
            if self.expected_payload.is_none() {
                let needed = HEADER_BYTES.saturating_sub(self.pending.len());
                let take = needed.min(input.len() - offset);
                self.pending.extend_from_slice(&input[offset..offset + take]);
                offset += take;
                if self.pending.len() < HEADER_BYTES { break; }

                let declared = u32::from_be_bytes([
                    self.pending[0], self.pending[1], self.pending[2], self.pending[3],
                ]) as usize;
                self.pending.clear();
                if declared == 0 { return Err(ProtocolError::EmptyFrame); }
                if declared > MAX_FRAME_BYTES {
                    return Err(ProtocolError::FrameTooLarge { declared, maximum: MAX_FRAME_BYTES });
                }
                self.expected_payload = Some(declared);
            }

            let expected = self.expected_payload.expect("set above");
            let needed = expected.saturating_sub(self.pending.len());
            let take = needed.min(input.len() - offset);
            self.pending.extend_from_slice(&input[offset..offset + take]);
            offset += take;

            if self.pending.len() == expected {
                output.push(std::mem::take(&mut self.pending));
                self.expected_payload = None;
            }
        }
        Ok(output)
    }

    pub fn finish(&self) -> Result<(), ProtocolError> {
        if self.expected_payload.is_some() || !self.pending.is_empty() {
            Err(ProtocolError::TruncatedFrame)
        } else {
            Ok(())
        }
    }
}

pub fn encode_frame(json: &[u8]) -> Result<Vec<u8>, ProtocolError> {
    if json.is_empty() { return Err(ProtocolError::EmptyFrame); }
    if json.len() > MAX_FRAME_BYTES {
        return Err(ProtocolError::FrameTooLarge { declared: json.len(), maximum: MAX_FRAME_BYTES });
    }
    let length = u32::try_from(json.len())
        .map_err(|_| ProtocolError::FrameTooLarge { declared: json.len(), maximum: MAX_FRAME_BYTES })?;
    let mut frame = Vec::with_capacity(HEADER_BYTES + json.len());
    frame.extend_from_slice(&length.to_be_bytes());
    frame.extend_from_slice(json);
    Ok(frame)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MessageKind { Command, Result, Event, Fault }

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Envelope {
    pub protocol: String,
    pub version: u16,
    pub kind: MessageKind,
    pub message_id: String,
    pub run_id: String,
    pub sequence: u64,
    pub sent_at: String,
    #[serde(default)]
    pub request_id: Option<String>,
    pub payload: Value,
}

fn valid_identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_IDENTIFIER_BYTES
        && value.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
}

pub fn parse_envelope(json: &[u8], expected_run_id: &str) -> Result<Envelope, ProtocolError> {
    if !valid_identifier(expected_run_id) { return Err(ProtocolError::InvalidIdentifier); }
    let envelope: Envelope = serde_json::from_slice(json).map_err(|_| ProtocolError::InvalidJson)?;
    if envelope.protocol != PROTOCOL_NAME { return Err(ProtocolError::UnsupportedProtocol); }
    if envelope.version != PROTOCOL_VERSION { return Err(ProtocolError::UnsupportedVersion(envelope.version)); }
    if !valid_identifier(&envelope.message_id)
        || !valid_identifier(&envelope.run_id)
        || envelope.run_id != expected_run_id
        || envelope.sequence == 0
        || envelope.request_id.as_deref().is_some_and(|id| !valid_identifier(id))
    {
        return Err(ProtocolError::InvalidIdentifier);
    }
    if envelope.sent_at.is_empty() || envelope.sent_at.len() > MAX_TIMESTAMP_BYTES || !envelope.sent_at.is_ascii() {
        return Err(ProtocolError::InvalidTimestamp);
    }
    Ok(envelope)
}

pub fn validate_worker_message(envelope: &Envelope) -> Result<(), ProtocolError> {
    match envelope.kind {
        MessageKind::Command => return Err(ProtocolError::UnexpectedWorkerCommand),
        MessageKind::Event => {
            let event = envelope.payload.get("event")
                .and_then(Value::as_str)
                .ok_or(ProtocolError::InvalidEnvelope("event payload requires string event"))?;
            match event {
                "tool.started" | "tool.completed" | "tool.failed"
                | "approval.required" | "approval.resolved"
                | "worker.stopping" | "worker.exited" => return Err(ProtocolError::ControllerOnlyEvent),
                "worker.ready" | "task.started" | "task.progress" | "task.completed"
                | "task.failed" | "subagent.started" | "subagent.finished"
                | "output.delta" | "worker.error" => {}
                "tool.requested" => {
                    let request_id = envelope.payload.get("request_id").and_then(Value::as_str)
                        .ok_or(ProtocolError::InvalidEnvelope("tool.requested requires request_id"))?;
                    if !valid_identifier(request_id) {
                        return Err(ProtocolError::InvalidEnvelope("tool.requested request_id is invalid"));
                    }
                }
                _ => return Err(ProtocolError::UnsupportedWorkerEvent),
            }
        }
        MessageKind::Result | MessageKind::Fault => {
            if envelope.request_id.as_deref().map_or(true, |id| !valid_identifier(id)) {
                return Err(ProtocolError::InvalidEnvelope("result/fault requires request_id"));
            }
        }
    }
    Ok(())
}

#[derive(Debug)]
pub struct SequenceGuard { next: u64 }

impl Default for SequenceGuard {
    fn default() -> Self { Self { next: 1 } }
}

impl SequenceGuard {
    pub fn new() -> Self { Self::default() }

    pub fn accept(&mut self, sequence: u64) -> Result<(), ProtocolError> {
        if sequence != self.next {
            return Err(ProtocolError::SequenceMismatch { expected: self.next, received: sequence });
        }
        self.next = self.next.checked_add(1)
            .ok_or(ProtocolError::InvalidEnvelope("sequence exhausted"))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn envelope(kind: &str, payload: &str, sequence: u64) -> Vec<u8> {
        format!(
            r#"{{"protocol":"winkterm.agent-worker","version":1,"kind":"{kind}","message_id":"m1","run_id":"r1","sequence":{sequence},"sent_at":"2026-12-06T00:00:00Z","payload":{payload}}}"#
        ).into_bytes()
    }

    #[test]
    fn decodes_fragmented_header_and_payload() {
        let encoded = encode_frame(br#"{"ok":true}"#).unwrap();
        let mut decoder = FrameDecoder::new();
        assert!(decoder.feed(&encoded[..2]).unwrap().is_empty());
        assert!(decoder.feed(&encoded[2..7]).unwrap().is_empty());
        assert_eq!(decoder.feed(&encoded[7..]).unwrap(), vec![br#"{"ok":true}"#.to_vec()]);
        assert_eq!(decoder.finish(), Ok(()));
    }

    #[test]
    fn decodes_coalesced_frames() {
        let mut bytes = encode_frame(b"one").unwrap();
        bytes.extend(encode_frame(b"two").unwrap());
        let mut decoder = FrameDecoder::new();
        assert_eq!(decoder.feed(&bytes).unwrap(), vec![b"one".to_vec(), b"two".to_vec()]);
    }

    #[test]
    fn rejects_zero_and_oversized_lengths() {
        let mut decoder = FrameDecoder::new();
        assert_eq!(decoder.feed(&[0, 0, 0, 0]), Err(ProtocolError::EmptyFrame));
        let too_large = (MAX_FRAME_BYTES as u32 + 1).to_be_bytes();
        assert!(matches!(decoder.feed(&too_large), Err(ProtocolError::FrameTooLarge { .. })));
    }

    #[test]
    fn rejects_truncated_eof() {
        let mut decoder = FrameDecoder::new();
        decoder.feed(&[0, 0]).unwrap();
        assert_eq!(decoder.finish(), Err(ProtocolError::TruncatedFrame));
    }

    #[test]
    fn rejects_oversized_read_chunk() {
        let mut decoder = FrameDecoder::new();
        assert_eq!(decoder.feed(&vec![0; MAX_READ_CHUNK_BYTES + 1]), Err(ProtocolError::ReadChunkTooLarge));
    }

    #[test]
    fn parses_valid_envelope_and_binds_run() {
        let parsed = parse_envelope(&envelope("event", r#"{"event":"worker.ready"}"#, 1), "r1").unwrap();
        assert_eq!(parsed.sequence, 1);
        assert!(parse_envelope(&envelope("event", r#"{"event":"worker.ready"}"#, 1), "other").is_err());
    }

    #[test]
    fn rejects_unknown_envelope_fields_and_versions() {
        let mut raw = envelope("event", r#"{"event":"worker.ready"}"#, 1);
        raw.pop();
        raw.extend_from_slice(br#","surprise":true}"#);
        assert_eq!(parse_envelope(&raw, "r1").unwrap_err(), ProtocolError::InvalidJson);
        let version = String::from_utf8(envelope("event", r#"{"event":"worker.ready"}"#, 1))
            .unwrap().replace(r#""version":1"#, r#""version":9"#);
        assert!(matches!(parse_envelope(version.as_bytes(), "r1"), Err(ProtocolError::UnsupportedVersion(9))));
    }

    #[test]
    fn sequence_guard_rejects_duplicate_and_gap() {
        let mut guard = SequenceGuard::new();
        assert_eq!(guard.accept(1), Ok(()));
        assert!(matches!(guard.accept(1), Err(ProtocolError::SequenceMismatch { expected: 2, received: 1 })));
        assert!(matches!(guard.accept(3), Err(ProtocolError::SequenceMismatch { expected: 2, received: 3 })));
        assert_eq!(guard.accept(2), Ok(()));
    }

    #[test]
    fn default_sequence_guard_starts_at_one() {
        let mut guard = SequenceGuard::default();
        assert_eq!(guard.accept(1), Ok(()));
    }

    #[test]
    fn rejects_result_without_request_correlation() {
        let result = parse_envelope(&envelope("result", "{}", 1), "r1").unwrap();
        assert_eq!(
            validate_worker_message(&result),
            Err(ProtocolError::InvalidEnvelope("result/fault requires request_id"))
        );
    }

    #[test]
    fn rejects_forged_controller_events() {
        let worker = parse_envelope(&envelope("event", r#"{"event":"tool.requested","request_id":"q1"}"#, 1), "r1").unwrap();
        assert_eq!(validate_worker_message(&worker), Ok(()));
        let forged = parse_envelope(&envelope("event", r#"{"event":"tool.completed"}"#, 2), "r1").unwrap();
        assert_eq!(validate_worker_message(&forged), Err(ProtocolError::ControllerOnlyEvent));
    }

    #[test]
    fn rejects_worker_commands_and_unknown_events() {
        let command = parse_envelope(&envelope("command", "{}", 1), "r1").unwrap();
        assert_eq!(validate_worker_message(&command), Err(ProtocolError::UnexpectedWorkerCommand));
        let unknown = parse_envelope(&envelope("event", r#"{"event":"future.event"}"#, 1), "r1").unwrap();
        assert_eq!(validate_worker_message(&unknown), Err(ProtocolError::UnsupportedWorkerEvent));
    }
}
