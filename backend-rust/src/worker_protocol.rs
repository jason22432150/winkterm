//! Bounded Agent Worker Protocol v1 framing and inbound validation.
//!
//! Wire format: 4-byte unsigned big-endian JSON payload length followed by
//! exactly that many UTF-8 JSON bytes. The decoder is incremental and keeps
//! at most MAX_FRAME_BYTES + 4 bytes of incomplete frame state.

use serde::de::{self, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};
use serde_json::{Map, Number, Value};
use std::collections::HashSet;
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
    StreamClosed,
    UnexpectedHandshakeState,
    DuplicateMessageId,
    DuplicateRequestId,
    UnknownRequestId,
    CorrelationLimit,
    InvalidCorrelationLimits,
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
            Self::StreamClosed => write!(f, "protocol stream is closed"),
            Self::UnexpectedHandshakeState => write!(f, "unexpected protocol handshake state"),
            Self::DuplicateMessageId => write!(f, "duplicate worker message identifier"),
            Self::DuplicateRequestId => write!(f, "duplicate request identifier"),
            Self::UnknownRequestId => write!(f, "no matching outstanding request"),
            Self::CorrelationLimit => write!(f, "run correlation capacity exhausted"),
            Self::InvalidCorrelationLimits => write!(f, "invalid correlation limits"),
        }
    }
}

impl std::error::Error for ProtocolError {}

#[derive(Debug, Default)]
pub struct FrameDecoder {
    pending: Vec<u8>,
    expected_payload: Option<usize>,
    fault: Option<ProtocolError>,
    closed: bool,
}

impl FrameDecoder {
    pub fn new() -> Self { Self::default() }
    pub fn buffered_len(&self) -> usize { self.pending.len() }

    /// A framing fault is terminal for this decoder/run. No frame from a
    /// failing feed is delivered, even if a valid frame preceded the fault.
    pub fn feed(&mut self, input: &[u8]) -> Result<Vec<Vec<u8>>, ProtocolError> {
        if let Some(fault) = &self.fault {
            return Err(fault.clone());
        }
        if self.closed {
            return Err(ProtocolError::StreamClosed);
        }
        match self.feed_inner(input) {
            Ok(frames) => Ok(frames),
            Err(fault) => {
                self.latch_fault(fault.clone());
                Err(fault)
            }
        }
    }

    fn latch_fault(&mut self, fault: ProtocolError) {
        self.pending = Vec::new();
        self.expected_payload = None;
        self.fault = Some(fault);
        self.closed = true;
    }

    fn feed_inner(&mut self, input: &[u8]) -> Result<Vec<Vec<u8>>, ProtocolError> {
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

    /// EOF seals the decoder, including when no frame is pending. Repeated
    /// finish calls return the original outcome; feed cannot reopen it.
    pub fn finish(&mut self) -> Result<(), ProtocolError> {
        if let Some(fault) = &self.fault {
            return Err(fault.clone());
        }
        if self.expected_payload.is_some() || !self.pending.is_empty() {
            let fault = ProtocolError::TruncatedFrame;
            self.latch_fault(fault.clone());
            return Err(fault);
        }
        self.closed = true;
        Ok(())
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

// Deserialize JSON once with duplicate-key rejection at every object level.
// serde_json's normal recursion limit remains enabled. Never return raw
// deserializer errors (which can contain untrusted input) to the caller.
struct StrictValue(Value);

impl<'de> Deserialize<'de> for StrictValue {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(StrictVisitor)
    }
}

struct StrictVisitor;

impl<'de> Visitor<'de> for StrictVisitor {
    type Value = StrictValue;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("JSON without duplicate object keys")
    }

    fn visit_bool<E: de::Error>(self, value: bool) -> Result<Self::Value, E> {
        Ok(StrictValue(Value::Bool(value)))
    }

    fn visit_i64<E: de::Error>(self, value: i64) -> Result<Self::Value, E> {
        Ok(StrictValue(Value::Number(Number::from(value))))
    }

    fn visit_u64<E: de::Error>(self, value: u64) -> Result<Self::Value, E> {
        Ok(StrictValue(Value::Number(Number::from(value))))
    }

    fn visit_f64<E: de::Error>(self, value: f64) -> Result<Self::Value, E> {
        Number::from_f64(value)
            .map(|number| StrictValue(Value::Number(number)))
            .ok_or_else(|| E::custom("invalid JSON number"))
    }

    fn visit_str<E: de::Error>(self, value: &str) -> Result<Self::Value, E> {
        Ok(StrictValue(Value::String(value.to_owned())))
    }

    fn visit_string<E: de::Error>(self, value: String) -> Result<Self::Value, E> {
        Ok(StrictValue(Value::String(value)))
    }

    fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(StrictValue(Value::Null))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        let mut values = Vec::new();
        while let Some(value) = seq.next_element::<StrictValue>()? {
            values.push(value.0);
        }
        Ok(StrictValue(Value::Array(values)))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let mut values = Map::new();
        while let Some(key) = map.next_key::<String>()? {
            if values.contains_key(&key) {
                return Err(de::Error::custom("duplicate JSON object key"));
            }
            let value = map.next_value::<StrictValue>()?;
            values.insert(key, value.0);
        }
        Ok(StrictValue(Value::Object(values)))
    }
}

pub fn parse_envelope(json: &[u8], expected_run_id: &str) -> Result<Envelope, ProtocolError> {
    if json.is_empty() {
        return Err(ProtocolError::EmptyFrame);
    }
    if json.len() > MAX_FRAME_BYTES {
        return Err(ProtocolError::FrameTooLarge {
            declared: json.len(),
            maximum: MAX_FRAME_BYTES,
        });
    }
    if !valid_identifier(expected_run_id) { return Err(ProtocolError::InvalidIdentifier); }
    let strict: StrictValue = serde_json::from_slice(json).map_err(|_| ProtocolError::InvalidJson)?;
    let envelope: Envelope = serde_json::from_value(strict.0).map_err(|_| ProtocolError::InvalidJson)?;
    if !envelope.payload.is_object() {
        return Err(ProtocolError::InvalidEnvelope("payload must be an object"));
    }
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
    if envelope.sent_at.is_empty() || envelope.sent_at.len() > MAX_TIMESTAMP_BYTES || !envelope.sent_at.bytes().all(|byte| byte.is_ascii_graphic()) {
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

/// Provisional hard ceilings, not measured production settings. IDs are
/// retained for the whole run; never evict a completed ID and allow replay.
pub const MAX_TRACKED_MESSAGES: usize = 4096;
pub const MAX_TRACKED_REQUESTS_PER_DIRECTION: usize = 1024;
pub const MAX_PENDING_REQUESTS_PER_DIRECTION: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CorrelationLimits {
    pub messages: usize,
    pub requests_per_direction: usize,
    pub pending_per_direction: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InboundState {
    AwaitingReady,
    ReadyObserved,
    Active,
    Closed,
}

#[derive(Default)]
struct RequestIds {
    seen: HashSet<String>,
    pending: HashSet<String>,
}

impl RequestIds {
    fn register(&mut self, id: &str, limits: CorrelationLimits) -> Result<(), ProtocolError> {
        if !valid_identifier(id) {
            return Err(ProtocolError::InvalidIdentifier);
        }
        if self.seen.contains(id) {
            return Err(ProtocolError::DuplicateRequestId);
        }
        if self.seen.len() >= limits.requests_per_direction
            || self.pending.len() >= limits.pending_per_direction
        {
            return Err(ProtocolError::CorrelationLimit);
        }
        self.seen.insert(id.to_owned());
        self.pending.insert(id.to_owned());
        Ok(())
    }

    fn resolve(&mut self, id: &str) -> Result<(), ProtocolError> {
        if !valid_identifier(id) {
            return Err(ProtocolError::InvalidIdentifier);
        }
        if !self.pending.remove(id) {
            return Err(ProtocolError::UnknownRequestId);
        }
        Ok(())
    }
}

/// Controller-owned inbound protocol bookkeeping for exactly one run.
/// This is not a transport, authorization decision, or proof of task effects.
/// A fault seals this guard; pending IDs remain available for reconciliation.
/// The controller must stop admission/transport on framing, I/O, or guard
/// failure. Never create a replacement guard for the same live run.
pub struct InboundGuard {
    run_id: String,
    limits: CorrelationLimits,
    sequence: SequenceGuard,
    seen_messages: HashSet<String>,
    controller_requests: RequestIds,
    worker_requests: RequestIds,
    state: InboundState,
    fault: Option<ProtocolError>,
}

impl InboundGuard {
    pub fn new(run_id: &str, limits: CorrelationLimits) -> Result<Self, ProtocolError> {
        if !valid_identifier(run_id) {
            return Err(ProtocolError::InvalidIdentifier);
        }
        if limits.messages == 0
            || limits.messages > MAX_TRACKED_MESSAGES
            || limits.requests_per_direction == 0
            || limits.requests_per_direction > MAX_TRACKED_REQUESTS_PER_DIRECTION
            || limits.pending_per_direction == 0
            || limits.pending_per_direction > MAX_PENDING_REQUESTS_PER_DIRECTION
            || limits.pending_per_direction > limits.requests_per_direction
        {
            return Err(ProtocolError::InvalidCorrelationLimits);
        }
        Ok(Self {
            run_id: run_id.to_owned(),
            limits,
            sequence: SequenceGuard::new(),
            seen_messages: HashSet::new(),
            controller_requests: RequestIds::default(),
            worker_requests: RequestIds::default(),
            state: InboundState::AwaitingReady,
            fault: None,
        })
    }

    pub fn state(&self) -> InboundState {
        self.state
    }

    pub fn close(&mut self) {
        self.state = InboundState::Closed;
    }

    /// Unresolved identifiers are not evidence of failure or cancellation.
    pub fn unresolved_controller_requests(&self) -> impl Iterator<Item = &str> {
        self.controller_requests.pending.iter().map(String::as_str)
    }

    pub fn unresolved_worker_requests(&self) -> impl Iterator<Item = &str> {
        self.worker_requests.pending.iter().map(String::as_str)
    }

    fn ensure_open(&self) -> Result<(), ProtocolError> {
        if let Some(fault) = &self.fault {
            return Err(fault.clone());
        }
        if self.state == InboundState::Closed {
            return Err(ProtocolError::StreamClosed);
        }
        Ok(())
    }

    fn ensure_active(&self) -> Result<(), ProtocolError> {
        self.ensure_open()?;
        if self.state != InboundState::Active {
            return Err(ProtocolError::UnexpectedHandshakeState);
        }
        Ok(())
    }

    fn finish_check<T>(&mut self, result: Result<T, ProtocolError>) -> Result<T, ProtocolError> {
        if let Err(fault) = &result {
            if self.fault.is_none() && self.state != InboundState::Closed {
                self.fault = Some(fault.clone());
                self.close();
            }
        }
        result
    }

    /// Called by the controller only after independently validating the
    /// observed version/capabilities against its configured expectations.
    /// ReadyObserved alone grants no permission to dispatch tools.
    pub fn confirm_ready(&mut self) -> Result<(), ProtocolError> {
        self.ensure_open()?;
        let result = if self.state == InboundState::ReadyObserved {
            self.state = InboundState::Active;
            Ok(())
        } else {
            Err(ProtocolError::UnexpectedHandshakeState)
        };
        self.finish_check(result)
    }

    /// Reserve a controller-generated command ID immediately before sending.
    /// On uncertain delivery close the run, keep pending IDs, and do not retry.
    pub fn register_controller_request(&mut self, id: &str) -> Result<(), ProtocolError> {
        let result = self.ensure_active()
            .and_then(|_| self.controller_requests.register(id, self.limits));
        self.finish_check(result)
    }

    /// Mark a Worker proposal's protocol response resolved only after the
    /// controller sends its actual response. This does not authorize a tool.
    pub fn resolve_worker_request(&mut self, id: &str) -> Result<(), ProtocolError> {
        let result = self.ensure_active().and_then(|_| self.worker_requests.resolve(id));
        self.finish_check(result)
    }

    /// Parse bytes internally, so callers cannot bypass envelope validation
    /// by constructing or modifying an Envelope before admission.
    pub fn accept(&mut self, json: &[u8]) -> Result<Envelope, ProtocolError> {
        self.ensure_open()?;
        let result = self.accept_inner(json);
        self.finish_check(result)
    }

    fn accept_inner(&mut self, json: &[u8]) -> Result<Envelope, ProtocolError> {
        let message = parse_envelope(json, &self.run_id)?;
        validate_worker_message(&message)?;
        self.sequence.accept(message.sequence)?;
        if self.seen_messages.contains(&message.message_id) {
            return Err(ProtocolError::DuplicateMessageId);
        }
        if self.seen_messages.len() >= self.limits.messages {
            return Err(ProtocolError::CorrelationLimit);
        }
        let event = message.payload.get("event").and_then(Value::as_str);
        match self.state {
            InboundState::AwaitingReady => {
                if message.kind != MessageKind::Event
                    || event != Some("worker.ready")
                    || message.request_id.is_some()
                {
                    return Err(ProtocolError::UnexpectedHandshakeState);
                }
                validate_ready_observation(&message.payload)?;
                self.state = InboundState::ReadyObserved;
            }
            InboundState::ReadyObserved | InboundState::Closed => {
                return Err(ProtocolError::UnexpectedHandshakeState);
            }
            InboundState::Active => match message.kind {
                MessageKind::Result | MessageKind::Fault => {
                    let id = message.request_id.as_deref()
                        .ok_or(ProtocolError::UnknownRequestId)?;
                    self.controller_requests.resolve(id)?;
                }
                MessageKind::Event => {
                    if event == Some("worker.ready") {
                        return Err(ProtocolError::UnexpectedHandshakeState);
                    }
                    // Events use message_id; a Worker Tool proposal carries its
                    // own request_id in payload, not a controller response ID.
                    if message.request_id.is_some() {
                        return Err(ProtocolError::InvalidEnvelope("event has response request_id"));
                    }
                    if event == Some("tool.requested") {
                        let id = message.payload.get("request_id").and_then(Value::as_str)
                            .ok_or(ProtocolError::UnknownRequestId)?;
                        self.worker_requests.register(id, self.limits)?;
                    }
                }
                MessageKind::Command => return Err(ProtocolError::UnexpectedWorkerCommand),
            },
        }
        self.seen_messages.insert(message.message_id.clone());
        Ok(message)
    }
}

fn validate_ready_observation(payload: &Value) -> Result<(), ProtocolError> {
    const MAX_CAPABILITIES: usize = 64;
    let fields = payload.as_object()
        .ok_or(ProtocolError::InvalidEnvelope("ready payload must be an object"))?;
    if fields.len() != 3 {
        return Err(ProtocolError::InvalidEnvelope("unexpected ready fields"));
    }
    let version = payload.get("worker_version").and_then(Value::as_str)
        .ok_or(ProtocolError::InvalidEnvelope("missing worker version"))?;
    if version.is_empty() || version.len() > MAX_IDENTIFIER_BYTES
        || !version.bytes().all(|byte| byte.is_ascii_graphic())
    {
        return Err(ProtocolError::InvalidEnvelope("invalid worker version"));
    }
    let capabilities = payload.get("capabilities").and_then(Value::as_array)
        .ok_or(ProtocolError::InvalidEnvelope("missing capabilities"))?;
    if capabilities.len() > MAX_CAPABILITIES {
        return Err(ProtocolError::InvalidEnvelope("too many capabilities"));
    }
    let mut seen = HashSet::new();
    for capability in capabilities {
        let id = capability.as_str().filter(|id| valid_identifier(id))
            .ok_or(ProtocolError::InvalidEnvelope("invalid capability identifier"))?;
        if !seen.insert(id) {
            return Err(ProtocolError::InvalidEnvelope("duplicate capability identifier"));
        }
    }
    Ok(())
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
        assert_eq!(decoder.feed(&too_large), Err(ProtocolError::EmptyFrame));
        let mut decoder = FrameDecoder::new();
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

    #[test]
    fn framing_fault_discards_batch_and_latches_first_error() {
        let mut decoder = FrameDecoder::new();
        let valid = encode_frame(b"{}").unwrap();
        let mut batch = valid.clone();
        batch.extend([0, 0, 0, 0]);
        assert_eq!(decoder.feed(&batch), Err(ProtocolError::EmptyFrame));
        assert_eq!(decoder.buffered_len(), 0);
        assert_eq!(decoder.feed(&valid), Err(ProtocolError::EmptyFrame));
        assert_eq!(decoder.finish(), Err(ProtocolError::EmptyFrame));
    }

    #[test]
    fn clean_eof_seals_decoder() {
        let mut decoder = FrameDecoder::new();
        assert_eq!(decoder.finish(), Ok(()));
        assert_eq!(decoder.finish(), Ok(()));
        assert_eq!(decoder.feed(&[]), Err(ProtocolError::StreamClosed));
    }

    #[test]
    fn partial_payload_eof_latches_truncation() {
        let mut decoder = FrameDecoder::new();
        decoder.feed(&[0, 0, 0, 2, b'{']).unwrap();
        assert_eq!(decoder.finish(), Err(ProtocolError::TruncatedFrame));
        assert_eq!(decoder.buffered_len(), 0);
        assert_eq!(decoder.feed(b"}"), Err(ProtocolError::TruncatedFrame));
        assert_eq!(decoder.finish(), Err(ProtocolError::TruncatedFrame));
    }

    #[test]
    fn accepts_maximum_frame_split_into_bounded_reads() {
        let payload = vec![b'x'; MAX_FRAME_BYTES];
        let frame = encode_frame(&payload).unwrap();
        let mut decoder = FrameDecoder::new();
        let mut frames = Vec::new();
        for chunk in frame.chunks(MAX_READ_CHUNK_BYTES) {
            frames.extend(decoder.feed(chunk).unwrap());
            assert!(decoder.buffered_len() <= MAX_FRAME_BYTES);
        }
        assert_eq!(frames, vec![payload]);
        assert_eq!(decoder.finish(), Ok(()));
    }

    #[test]
    fn direct_parser_enforces_frame_bounds_and_utf8() {
        assert_eq!(parse_envelope(&[], "r1").unwrap_err(), ProtocolError::EmptyFrame);
        let oversized = vec![b' '; MAX_FRAME_BYTES + 1];
        assert!(matches!(parse_envelope(&oversized, "r1"), Err(ProtocolError::FrameTooLarge { .. })));
        assert_eq!(parse_envelope(&[0xff], "r1").unwrap_err(), ProtocolError::InvalidJson);
        assert_eq!(parse_envelope(b"{", "r1").unwrap_err(), ProtocolError::InvalidJson);
        let mut trailing = envelope("event", r#"{"event":"worker.ready"}"#, 1);
        trailing.extend(b"{}");
        assert_eq!(parse_envelope(&trailing, "r1").unwrap_err(), ProtocolError::InvalidJson);
    }

    #[test]
    fn rejects_duplicate_keys_even_nested_and_escaped() {
        for payload in [
            r#"{"event":"worker.ready","event":"tool.completed"}"#,
            r#"{"event":"worker.ready","nested":{"secret":1,"secret":2}}"#,
            r#"{"event":"worker.ready","array":[{"a":1,"\u0061":2}]}"#,
        ] {
            let error = parse_envelope(&envelope("event", payload, 1), "r1").unwrap_err();
            assert_eq!(error, ProtocolError::InvalidJson);
            assert_eq!(error.to_string(), "invalid protocol JSON");
        }
        let raw = String::from_utf8(envelope("event", "{}", 1)).unwrap()
            .replace(r#""version":1"#, r#""version":1,"version":1"#);
        assert_eq!(parse_envelope(raw.as_bytes(), "r1").unwrap_err(), ProtocolError::InvalidJson);
    }

    #[test]
    fn accepts_distinct_keys_and_normal_json_values() {
        let parsed = parse_envelope(&envelope("event",
            r#"{"event":"worker.ready","items":[null,true,false,-1,2,1.25,"text",{"a":1},{"a":2}]}"#, 1), "r1").unwrap();
        assert_eq!(parsed.payload["items"][0], Value::Null);
        assert_eq!(parsed.payload["items"][5].as_f64(), Some(1.25));
        assert_eq!(parsed.payload["items"][8]["a"].as_i64(), Some(2));
    }

    #[test]
    fn rejects_non_object_payload_and_control_timestamp() {
        assert_eq!(parse_envelope(&envelope("event", "[]", 1), "r1").unwrap_err(),
            ProtocolError::InvalidEnvelope("payload must be an object"));
        let raw = String::from_utf8(envelope("event", "{}", 1)).unwrap()
            .replace("2026-12-06T00:00:00Z", r#"2026-12-06\n"#);
        assert_eq!(parse_envelope(raw.as_bytes(), "r1").unwrap_err(), ProtocolError::InvalidTimestamp);
    }

    #[test]
    fn rejects_excessive_json_nesting() {
        let payload = format!(r#"{{"nested":{}null{}}}"#, "[".repeat(150), "]".repeat(150));
        assert_eq!(parse_envelope(&envelope("event", &payload, 1), "r1").unwrap_err(), ProtocolError::InvalidJson);
    }

    fn guarded_message(kind: &str, id: &str, sequence: u64, request: Option<&str>, payload: Value) -> Vec<u8> {
        let mut message = serde_json::json!({
            "protocol": PROTOCOL_NAME, "version": 1, "kind": kind,
            "message_id": id, "run_id": "r1", "sequence": sequence,
            "sent_at": "2026-12-06T00:00:00Z", "payload": payload
        });
        if let Some(request) = request {
            message["request_id"] = Value::String(request.to_owned());
        }
        serde_json::to_vec(&message).unwrap()
    }

    fn ready_message(id: &str, sequence: u64) -> Vec<u8> {
        guarded_message("event", id, sequence, None,
            serde_json::json!({"event":"worker.ready","worker_version":"1.0","capabilities":[]}))
    }

    fn guard_limits() -> CorrelationLimits {
        CorrelationLimits { messages: 16, requests_per_direction: 4, pending_per_direction: 2 }
    }

    fn active_guard() -> InboundGuard {
        let mut guard = InboundGuard::new("r1", guard_limits()).unwrap();
        guard.accept(&ready_message("ready", 1)).unwrap();
        assert_eq!(guard.state(), InboundState::ReadyObserved);
        guard.confirm_ready().unwrap();
        guard
    }

    fn result_message(id: &str, sequence: u64, request: &str) -> Vec<u8> {
        guarded_message("result", id, sequence, Some(request), serde_json::json!({}))
    }

    fn tool_message(id: &str, sequence: u64, request: &str) -> Vec<u8> {
        guarded_message("event", id, sequence, None,
            serde_json::json!({"event":"tool.requested","request_id":request}))
    }

    #[test]
    fn guard_requires_ready_and_explicit_controller_confirmation() {
        let mut guard = InboundGuard::new("r1", guard_limits()).unwrap();
        guard.accept(&ready_message("ready", 1)).unwrap();
        assert_eq!(guard.state(), InboundState::ReadyObserved);
        assert_eq!(guard.accept(&tool_message("tool", 2, "req")).unwrap_err(),
            ProtocolError::UnexpectedHandshakeState);
        assert_eq!(guard.state(), InboundState::Closed);
        assert_eq!(guard.confirm_ready(), Err(ProtocolError::UnexpectedHandshakeState));
        let mut guard = InboundGuard::new("r1", guard_limits()).unwrap();
        assert_eq!(guard.confirm_ready(), Err(ProtocolError::UnexpectedHandshakeState));
        let mut guard = InboundGuard::new("r1", guard_limits()).unwrap();
        assert_eq!(guard.accept(&tool_message("tool", 1, "req")).unwrap_err(),
            ProtocolError::UnexpectedHandshakeState);
    }

    #[test]
    fn guard_rejects_invalid_ready_and_second_ready() {
        let mut guard = InboundGuard::new("r1", guard_limits()).unwrap();
        let invalid = guarded_message("event", "m1", 1, None, serde_json::json!({
            "event":"worker.ready","worker_version":"1.0","capabilities":["tool","tool"]
        }));
        assert!(matches!(guard.accept(&invalid), Err(ProtocolError::InvalidEnvelope(_))));
        let mut guard = active_guard();
        assert_eq!(guard.accept(&ready_message("again", 2)).unwrap_err(),
            ProtocolError::UnexpectedHandshakeState);
    }

    #[test]
    fn guard_correlates_out_of_order_results_and_faults_once() {
        let mut guard = active_guard();
        guard.register_controller_request("q1").unwrap();
        guard.register_controller_request("q2").unwrap();
        guard.accept(&result_message("m2", 2, "q2")).unwrap();
        let fault = guarded_message("fault", "m3", 3, Some("q1"), serde_json::json!({}));
        guard.accept(&fault).unwrap();
        assert_eq!(guard.unresolved_controller_requests().count(), 0);
        assert_eq!(guard.accept(&result_message("m4", 4, "q2")).unwrap_err(),
            ProtocolError::UnknownRequestId);
    }

    #[test]
    fn guard_rejects_unsolicited_response_and_keeps_pending_ids() {
        let mut guard = active_guard();
        guard.register_controller_request("real").unwrap();
        assert_eq!(guard.accept(&result_message("m2", 2, "unsolicited")).unwrap_err(),
            ProtocolError::UnknownRequestId);
        assert_eq!(guard.unresolved_controller_requests().collect::<Vec<_>>(), vec!["real"]);
        assert_eq!(guard.accept(&result_message("m2", 2, "real")).unwrap_err(),
            ProtocolError::UnknownRequestId);
    }

    #[test]
    fn guard_rejects_message_replay_with_fresh_sequence() {
        let mut guard = active_guard();
        guard.register_controller_request("q1").unwrap();
        assert_eq!(guard.accept(&result_message("ready", 2, "q1")).unwrap_err(),
            ProtocolError::DuplicateMessageId);
        assert_eq!(guard.unresolved_controller_requests().count(), 1);
    }

    #[test]
    fn guard_tracks_both_request_directions_independently() {
        let mut guard = active_guard();
        guard.register_controller_request("same").unwrap();
        guard.accept(&tool_message("tool", 2, "same")).unwrap();
        guard.resolve_worker_request("same").unwrap();
        assert_eq!(guard.unresolved_controller_requests().count(), 1);
        guard.accept(&result_message("result", 3, "same")).unwrap();
        assert_eq!(guard.unresolved_controller_requests().count(), 0);
        assert_eq!(guard.unresolved_worker_requests().count(), 0);
        assert_eq!(guard.accept(&tool_message("tool2", 4, "same")).unwrap_err(),
            ProtocolError::DuplicateRequestId);
    }

    #[test]
    fn guard_rejects_reused_controller_id_after_completion() {
        let mut guard = active_guard();
        guard.register_controller_request("q").unwrap();
        guard.accept(&result_message("result", 2, "q")).unwrap();
        assert_eq!(guard.register_controller_request("q"), Err(ProtocolError::DuplicateRequestId));
        assert_eq!(guard.state(), InboundState::Closed);
    }

    #[test]
    fn guard_caps_pending_and_lifetime_requests_without_eviction() {
        let mut guard = active_guard();
        guard.register_controller_request("q1").unwrap();
        guard.register_controller_request("q2").unwrap();
        assert_eq!(guard.register_controller_request("q3"), Err(ProtocolError::CorrelationLimit));
        let mut guard = active_guard();
        for sequence in 2..=5 {
            let id = format!("q{sequence}");
            guard.register_controller_request(&id).unwrap();
            guard.accept(&result_message(&format!("m{sequence}"), sequence, &id)).unwrap();
        }
        assert_eq!(guard.register_controller_request("q6"), Err(ProtocolError::CorrelationLimit));
    }

    #[test]
    fn guard_caps_inbound_messages_and_worker_proposals() {
        let mut guard = InboundGuard::new("r1", CorrelationLimits {
            messages: 2, ..guard_limits()
        }).unwrap();
        guard.accept(&ready_message("ready", 1)).unwrap();
        guard.confirm_ready().unwrap();
        guard.accept(&tool_message("m2", 2, "q1")).unwrap();
        guard.resolve_worker_request("q1").unwrap();
        assert_eq!(guard.accept(&tool_message("m3", 3, "q2")).unwrap_err(),
            ProtocolError::CorrelationLimit);
        let mut guard = active_guard();
        guard.accept(&tool_message("m2", 2, "q1")).unwrap();
        guard.accept(&tool_message("m3", 3, "q2")).unwrap();
        assert_eq!(guard.accept(&tool_message("m4", 4, "q3")).unwrap_err(),
            ProtocolError::CorrelationLimit);
    }

    #[test]
    fn guard_close_retains_unknown_outcomes_and_never_reopens() {
        let mut guard = active_guard();
        guard.register_controller_request("q1").unwrap();
        guard.accept(&tool_message("m2", 2, "q2")).unwrap();
        guard.close();
        assert_eq!(guard.unresolved_controller_requests().count(), 1);
        assert_eq!(guard.unresolved_worker_requests().count(), 1);
        assert_eq!(guard.accept(&result_message("m3", 3, "q1")).unwrap_err(), ProtocolError::StreamClosed);
        assert_eq!(guard.resolve_worker_request("q2"), Err(ProtocolError::StreamClosed));
    }

    #[test]
    fn guard_enforces_limits_run_binding_and_terminal_sequence_faults() {
        assert!(matches!(InboundGuard::new("r1", CorrelationLimits {
            messages: MAX_TRACKED_MESSAGES + 1, ..guard_limits()
        }), Err(ProtocolError::InvalidCorrelationLimits)));
        let mut guard = active_guard();
        assert!(matches!(guard.accept(&tool_message("m3", 3, "q")), Err(ProtocolError::SequenceMismatch { .. })));
        assert!(matches!(guard.accept(&tool_message("m2", 2, "q")), Err(ProtocolError::SequenceMismatch { .. })));
        let mut guard = InboundGuard::new("other", guard_limits()).unwrap();
        assert_eq!(guard.accept(&ready_message("ready", 1)).unwrap_err(), ProtocolError::InvalidIdentifier);
    }
}
