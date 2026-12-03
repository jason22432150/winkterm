//! Pure approval boundary for future terminal tools.
//! This module never executes a command, resolves a terminal, or calls a provider.
//! The caller must own a slot per authenticated socket and recheck live
//! authorization, route policy, and the exact terminal handle before dispatch.
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};
use uuid::Uuid;

const MAX_PROPOSAL_BYTES: usize = 8192;
const MAX_COMMAND_BYTES: usize = 4096;
const APPROVAL_TTL: Duration = Duration::from_secs(60);

/// The client selects the scope; a provider cannot grant or change it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionScope {
    #[default]
    PreviewOnly,
    IndependentLocal,
    // Internal actor milestone only; not accepted from or sent to the wire yet.
    #[serde(skip)]
    IndependentSsh,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ApprovalPolicy { Deny, ReadOnly, Ask }

impl ApprovalPolicy {
    pub fn parse(value: &str) -> Result<Self, &'static str> {
        match value {
            "deny" => Ok(Self::Deny),
            "read_only" => Ok(Self::ReadOnly),
            "ask" => Ok(Self::Ask),
            _ => Err("Unsupported approval policy"),
        }
    }
}

#[derive(Deserialize)]
#[serde(tag = "tool", rename_all = "snake_case", deny_unknown_fields)]
enum ToolInput {
    TerminalExec { command: String },
}

/// Model output supplies only the proposed command, not the destination.
pub struct CommandProposal { command: String }

impl CommandProposal {
    pub fn parse(encoded: &str) -> Result<Self, &'static str> {
        if encoded.len() > MAX_PROPOSAL_BYTES { return Err("Tool proposal too large"); }
        let ToolInput::TerminalExec { command } = serde_json::from_str(encoded)
            .map_err(|_| "Invalid or unsupported terminal tool")?;
        if command.trim().is_empty() || command.len() > MAX_COMMAND_BYTES ||
            command.chars().any(char::is_control) ||
            command.chars().any(|c| matches!(c, '\u{2028}' | '\u{2029}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200e}' | '\u{200f}'))
        {
            return Err("Invalid terminal command");
        }
        Ok(Self { command })
    }

    pub fn command(&self) -> &str { &self.command }
}

/// Server-selected identity, never deserialized from provider output.
/// The instance UUID must identify the particular live handle, not merely
/// a reusable terminal session name.
#[derive(Clone, PartialEq, Eq)]
pub struct ApprovalContext {
    owner: String,
    conversation: String,
    generation: Uuid,
    terminal_id: String,
    terminal_instance: Uuid,
    scope: ExecutionScope,
}

impl ApprovalContext {
    pub fn new(owner: String, conversation: String, generation: Uuid,
        terminal_id: String, terminal_instance: Uuid) -> Result<Self, &'static str>
    {
        if owner.is_empty() || owner.len() > 64 ||
            !owner.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_')) ||
            !crate::ai_chat::valid_conversation_id(&conversation) ||
            !crate::terminal::valid_session_id(&terminal_id) ||
            generation.is_nil() || terminal_instance.is_nil()
        { return Err("Invalid tool approval context"); }
        Ok(Self { owner, conversation, generation, terminal_id, terminal_instance, scope: ExecutionScope::PreviewOnly })
    }

    pub fn with_scope(mut self, scope: ExecutionScope) -> Self {
        self.scope = scope;
        self
    }
    pub fn scope(&self) -> ExecutionScope { self.scope }

    pub fn terminal_id(&self) -> &str { &self.terminal_id }
    pub fn terminal_instance(&self) -> Uuid { self.terminal_instance }
}

#[derive(Serialize)]
pub struct ApprovalNotice<'a> {
    #[serde(serialize_with = "serialize_uuid")]
    pub approval_id: Uuid,
    pub terminal_id: &'a str,
    pub conversation_id: &'a str,
    pub tool: &'static str,
    pub command: &'a str,
    pub expires_in_seconds: u64,
    pub scope: ExecutionScope,
}

fn serialize_uuid<S: serde::Serializer>(id: &Uuid, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.collect_str(id)
}

struct Pending {
    id: Uuid,
    context: ApprovalContext,
    proposal: CommandProposal,
    deadline: Instant,
}

/// A single, non-cloneable authorization to dispatch the exact proposal.
/// Consuming this value is not itself an authorization or terminal write:
/// the live lease, route policy and instance must still be checked.
pub struct ApprovedCommand {
    context: ApprovalContext,
    proposal: CommandProposal,
    deadline: Instant,
}

impl ApprovedCommand {
    pub fn into_parts(self, current: &ApprovalContext, policy: ApprovalPolicy, now: Instant)
        -> Result<(ApprovalContext, CommandProposal), &'static str>
    {
        if policy != ApprovalPolicy::Ask || &self.context != current || now >= self.deadline {
            return Err("Tool authorization no longer valid");
        }
        Ok((self.context, self.proposal))
    }
}

#[derive(Default)]
pub struct ApprovalSlot { pending: Option<Pending> }

impl ApprovalSlot {
    pub fn propose(&mut self, policy: ApprovalPolicy, context: ApprovalContext,
        proposal: CommandProposal, now: Instant) -> Result<ApprovalNotice<'_>, &'static str>
    {
        self.expire(now);
        if policy != ApprovalPolicy::Ask { return Err("Terminal command requires explicit approval"); }
        if self.pending.is_some() { return Err("Tool approval already pending"); }
        let deadline = now.checked_add(APPROVAL_TTL).ok_or("Invalid approval deadline")?;
        let pending = self.pending.insert(Pending {
            id: Uuid::new_v4(), context, proposal, deadline,
        });
        Ok(ApprovalNotice {
            approval_id: pending.id,
            terminal_id: &pending.context.terminal_id,
            conversation_id: &pending.context.conversation,
            tool: "terminal_exec",
            command: pending.proposal.command(),
            expires_in_seconds: APPROVAL_TTL.as_secs(),
            scope: pending.context.scope(),
        })
    }

    /// Only the original context and approval ID can settle this slot.
    /// Decisions cannot replace the command or destination.
    pub fn decide(&mut self, id: Uuid, current: &ApprovalContext,
        approved: bool, policy: ApprovalPolicy, now: Instant)
        -> Result<Option<ApprovedCommand>, &'static str>
    {
        self.expire(now);
        let pending = self.pending.as_ref().ok_or("No pending tool approval")?;
        if pending.id != id || &pending.context != current {
            return Err("Tool approval does not match current context");
        }
        let pending = self.pending.take().ok_or("No pending tool approval")?;
        if !approved || policy != ApprovalPolicy::Ask { return Ok(None); }
        Ok(Some(ApprovedCommand { context: pending.context, proposal: pending.proposal,
            deadline: pending.deadline }))
    }

    pub fn expire(&mut self, now: Instant) -> bool {
        if self.pending.as_ref().is_some_and(|p| now >= p.deadline) {
            self.pending = None;
            true
        } else { false }
    }

    pub fn cancel(&mut self) { self.pending = None; }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn context() -> ApprovalContext {
        ApprovalContext::new("operator".into(), "conv-1".into(), Uuid::new_v4(),
            "terminal-1".into(), Uuid::new_v4()).unwrap()
    }

    fn proposal() -> CommandProposal {
        CommandProposal::parse(r#"{"tool":"terminal_exec","command":"printf hello"}"#).unwrap()
    }

    #[test]
    fn strict_proposals_reject_model_selected_targets_and_hidden_input() {
        for invalid in [
            r#"{"tool":"shell","command":"echo x"}"#,
            r#"{"tool":"terminal_exec","command":"echo x","terminal_id":"other"}"#,
            r#"{"tool":"terminal_exec","command":"echo x","approved":true}"#,
            r#"{"tool":"terminal_exec","command":"echo x","command":"echo y"}"#,
            r#"{"tool":"terminal_exec","command":"echo x\nwhoami"}"#,
            r#"{"tool":"terminal_exec","command":"echo x\u001b"}"#,
            r#"{"tool":"terminal_exec","command":"echo \u202ehidden"}"#,
            r#"{"tool":"terminal_exec","command":" "}"#,
        ] { assert!(CommandProposal::parse(invalid).is_err()); }
        assert!(CommandProposal::parse(&json!({"tool":"terminal_exec","command":"x".repeat(MAX_COMMAND_BYTES+1)}).to_string()).is_err());
        assert!(CommandProposal::parse(&" ".repeat(MAX_PROPOSAL_BYTES+1)).is_err());
        assert_eq!(proposal().command(), "printf hello");
    }

    #[test]
    fn approval_notice_serializes_uuid_as_wire_string() {
        let mut slot = ApprovalSlot::default();
        let notice = slot.propose(ApprovalPolicy::Ask, context(), proposal(), Instant::now()).unwrap();
        assert_eq!(serde_json::to_value(&notice).unwrap(), json!({
            "approval_id": notice.approval_id.to_string(),
            "terminal_id": "terminal-1",
            "conversation_id": "conv-1",
            "tool": "terminal_exec",
            "command": "printf hello",
            "expires_in_seconds": 60,
            "scope": "preview_only"
        }));
    }

    #[test]
    fn policy_deny_and_read_only_cannot_grant_commands() {
        let mut slot = ApprovalSlot::default();
        let ctx = context();
        let now = Instant::now();
        for policy in [ApprovalPolicy::Deny, ApprovalPolicy::ReadOnly] {
            assert!(slot.propose(policy, ctx.clone(), proposal(), now).is_err());
        }
        assert!(ApprovalPolicy::parse("auto").is_err());
        let id = slot.propose(ApprovalPolicy::Ask, ctx.clone(), proposal(), now).unwrap().approval_id;
        assert!(slot.decide(id, &ctx, true, ApprovalPolicy::Deny, now).unwrap().is_none());
        assert!(slot.decide(id, &ctx, true, ApprovalPolicy::Ask, now).is_err());
    }

    #[test]
    fn approval_is_bound_to_original_context_and_consumed_once() {
        let mut slot = ApprovalSlot::default();
        let ctx = context();
        let now = Instant::now();
        let notice = slot.propose(ApprovalPolicy::Ask, ctx.clone(), proposal(), now).unwrap();
        assert_eq!(notice.command, "printf hello");
        let id = notice.approval_id;
        assert!(slot.propose(ApprovalPolicy::Ask, ctx.clone(), proposal(), now).is_err());
        let mut wrong = ctx.clone();
        wrong.owner = "another".into();
        assert!(slot.decide(id, &wrong, true, ApprovalPolicy::Ask, now).is_err());
        wrong = ctx.clone();
        wrong.generation = Uuid::new_v4();
        assert!(slot.decide(id, &wrong, true, ApprovalPolicy::Ask, now).is_err());
        wrong = ctx.clone();
        wrong.conversation = "other".into();
        assert!(slot.decide(id, &wrong, true, ApprovalPolicy::Ask, now).is_err());
        wrong = ctx.clone().with_scope(ExecutionScope::IndependentLocal);
        assert!(slot.decide(id, &wrong, true, ApprovalPolicy::Ask, now).is_err());
        wrong = ctx.clone();
        wrong.terminal_instance = Uuid::new_v4();
        assert!(slot.decide(id, &wrong, true, ApprovalPolicy::Ask, now).is_err());
        assert!(slot.decide(Uuid::new_v4(), &ctx, true, ApprovalPolicy::Ask, now).is_err());
        let approved = slot.decide(id, &ctx, true, ApprovalPolicy::Ask, now).unwrap().unwrap();
        assert!(slot.decide(id, &ctx, true, ApprovalPolicy::Ask, now).is_err());
        let (target, command) = approved.into_parts(&ctx, ApprovalPolicy::Ask, now).unwrap();
        assert_eq!(target.terminal_id(), "terminal-1");
        assert_eq!(command.command(), "printf hello");
    }

    #[test]
    fn expiry_denial_cancel_and_dispatch_recheck() {
        let mut slot = ApprovalSlot::default();
        let ctx = context();
        let now = Instant::now();
        let id = slot.propose(ApprovalPolicy::Ask, ctx.clone(), proposal(), now).unwrap().approval_id;
        assert!(slot.decide(id, &ctx, true, ApprovalPolicy::Ask, now + APPROVAL_TTL).is_err());
        let id = slot.propose(ApprovalPolicy::Ask, ctx.clone(), proposal(), now).unwrap().approval_id;
        assert!(slot.decide(id, &ctx, false, ApprovalPolicy::Ask, now).unwrap().is_none());
        let id = slot.propose(ApprovalPolicy::Ask, ctx.clone(), proposal(), now).unwrap().approval_id;
        slot.cancel();
        assert!(slot.decide(id, &ctx, true, ApprovalPolicy::Ask, now).is_err());
        let id = slot.propose(ApprovalPolicy::Ask, ctx.clone(), proposal(), now).unwrap().approval_id;
        let approved = slot.decide(id, &ctx, true, ApprovalPolicy::Ask, now).unwrap().unwrap();
        assert!(approved.into_parts(&ctx, ApprovalPolicy::Ask, now + APPROVAL_TTL).is_err());
        let id = slot.propose(ApprovalPolicy::Ask, ctx.clone(), proposal(), now).unwrap().approval_id;
        let approved = slot.decide(id, &ctx, true, ApprovalPolicy::Ask, now).unwrap().unwrap();
        assert!(approved.into_parts(&ctx, ApprovalPolicy::ReadOnly, now).is_err());
    }

    #[test]
    fn socket_owned_slots_do_not_share_approvals() {
        let mut first = ApprovalSlot::default();
        let mut second = ApprovalSlot::default();
        let ctx = context();
        let now = Instant::now();
        let id = first.propose(ApprovalPolicy::Ask, ctx.clone(), proposal(), now).unwrap().approval_id;
        assert!(second.decide(id, &ctx, true, ApprovalPolicy::Ask, now).is_err());
        first.cancel();
        assert!(first.decide(id, &ctx, true, ApprovalPolicy::Ask, now).is_err());
    }
}
