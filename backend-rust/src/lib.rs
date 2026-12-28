pub mod auth;
mod web_session;
pub mod config;
pub mod server;
pub mod storage;
pub mod terminal;
pub mod tickets;
pub mod ssh;
pub mod ssh_terminal;
pub mod sftp;
pub mod sftp_chunk;

pub mod vault;

pub mod vault_key_source;

pub mod vault_maintenance;

#[cfg(windows)]
mod vault_windows_acl;

mod rate_limit;

mod work_limit;

mod session_lifecycle;

mod ws_lifecycle;

pub mod ai_chat;

pub mod ai_sse;

pub mod ai_http;

pub mod ai_ws;

pub mod ai_history;

pub mod ai_provider;
pub mod ai_ollama;

pub mod ai_anthropic;

mod ai_profiles;

pub mod ai_approval;

pub mod ai_tool;

pub mod managed_tool_registry;

mod ai_target;
mod shared_pty;

pub mod ai_local_exec;

#[cfg(windows)]
pub mod ai_windows_job;

#[cfg(windows)]
mod ai_windows_exec;

mod ai_local_policy;

pub mod ai_ssh_exec;

#[cfg(test)]
mod ai_ssh_actor_tests;

pub mod ai_result_analysis;

pub mod ai_reviewer;

pub mod ai_codex;

// Not reachable from production routes until real CLI isolation is validated.
#[cfg(all(test, unix))]
mod ai_codex_process;

#[cfg(all(test, windows))]
mod ai_codex_windows;

// Experimental VNC transport, relay and independent worker admission.
mod vnc_tunnel;

mod vnc_actor;

mod vnc_limit;

pub mod worker_protocol;

pub mod worker_platform;

pub mod worker_supervisor;

pub mod worker_budget;

pub mod worker_pipe;

pub mod worker_native;

pub mod static_web;

pub mod desktop_ai;
pub mod desktop_secrets;
pub mod desktop_agents;
pub mod desktop_cloud;

mod desktop_browser_url;
pub mod desktop_browser;
