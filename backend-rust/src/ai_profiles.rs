//! Bounded, administrator-configured model registry. SQLite routes reference
//! provider/model pairs; they never provide network endpoints or secrets.
use crate::{ai_provider::{ModelClient, ProviderKind}, storage::ModelRoute};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use zeroize::Zeroizing;

pub(crate) const TASK_MODES: [&str; 5] = ["chat", "craft", "ask", "terminal", "reviewer"];
const MAX_PROFILES: usize = 16;

#[derive(Serialize)]
pub(crate) struct ModelSummary {
    provider: &'static str,
    model: String,
    is_default: bool,
}

#[derive(Serialize)]
struct EffectiveModel {
    provider: &'static str,
    model: String,
}

#[derive(Serialize)]
pub(crate) struct RouteSummary {
    mode: &'static str,
    implemented: bool,
    configured: Option<ModelRoute>,
    effective: Option<EffectiveModel>,
    status: &'static str,
}

#[derive(Serialize)]
pub(crate) struct ModelInventory {
    enabled: bool,
    models: Vec<ModelSummary>,
    routes: Vec<RouteSummary>,
}

pub(crate) fn inventory(profiles: Option<&ModelProfiles>, routes: &[ModelRoute]) -> ModelInventory {
    let models = profiles.map(|registry| registry.entries.iter().enumerate().map(|(index, entry)| {
        ModelSummary { provider: entry.kind.name(), model: entry.model.clone(),
            is_default: index == registry.default }
    }).collect()).unwrap_or_default();
    let routes = TASK_MODES.into_iter().map(|mode| {
        let configured = routes.iter().find(|route| route.mode == mode);
        let (status, effective) = match profiles {
            None => ("disabled", None),
            Some(_) if configured.is_none() && mode != "chat" => ("unconfigured", None),
            Some(registry) => match registry.select(mode, configured) {
                Ok(selected) => (if configured.is_some() { "configured" } else { "default" },
                    Some(EffectiveModel { provider: selected.kind.name(), model: selected.model.clone() })),
                Err(_) => ("unavailable", None),
            },
        };
        RouteSummary { mode, implemented: mode == "chat", configured: configured.cloned(), effective, status }
    }).collect();
    ModelInventory { enabled: profiles.is_some(), models, routes }
}
const MAX_CONFIG_BYTES: usize = 32 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProfileSpec {
    provider: String,
    model: String,
    base_url: String,
    #[serde(default)]
    api_key_env: Option<String>,
    #[serde(default)]
    default: bool,
}

pub(crate) struct ConfiguredModel {
    pub(crate) kind: ProviderKind,
    pub(crate) model: String,
    pub(crate) client: ModelClient,
}

impl ConfiguredModel {
    fn new(kind: ProviderKind, base: &str, key: Option<&str>, model: &str) -> Result<Self, &'static str> {
        if model.trim().is_empty() || model.len() > 160 || model.trim() != model ||
            model.chars().any(char::is_control) {
            return Err("Invalid AI model name");
        }
        if base.len() > 2048 { return Err("Invalid model base URL"); }
        Ok(Self { kind, model: model.to_owned(), client: ModelClient::new(kind, base, key)? })
    }
}

pub(crate) struct ModelProfiles {
    entries: Vec<Arc<ConfiguredModel>>,
    default: usize,
}

impl ModelProfiles {
    pub(crate) fn single(kind: ProviderKind, base: &str, key: Option<&str>, model: &str) -> Result<Self, &'static str> {
        Ok(Self { entries: vec![Arc::new(ConfiguredModel::new(kind, base, key, model)?)], default: 0 })
    }

    pub(crate) fn parse(encoded: &str, mut read_key: impl FnMut(&str) -> Result<Zeroizing<String>, &'static str>)
        -> Result<Self, &'static str>
    {
        if encoded.len() > MAX_CONFIG_BYTES { return Err("AI profile configuration too large"); }
        let specs: Vec<ProfileSpec> = serde_json::from_str(encoded).map_err(|_| "Invalid AI profile configuration")?;
        if specs.is_empty() || specs.len() > MAX_PROFILES { return Err("Invalid AI profile count"); }
        let mut entries: Vec<Arc<ConfiguredModel>> = Vec::with_capacity(specs.len());
        let mut default = None;
        for spec in specs {
            let kind = ProviderKind::parse(&spec.provider)?;
            if entries.iter().any(|entry| entry.kind == kind && entry.model == spec.model) {
                return Err("Duplicate AI provider/model pair");
            }
            let key = match spec.api_key_env {
                Some(name) => {
                    let suffix = name.strip_prefix("WINKTERM_AI_KEY_").ok_or("Invalid AI key environment reference")?;
                    if suffix.is_empty() || suffix.len() > 64 ||
                        !suffix.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_') {
                        return Err("Invalid AI key environment reference");
                    }
                    Some(read_key(&name)?)
                }
                None => None,
            };
            if spec.default && default.replace(entries.len()).is_some() {
                return Err("Multiple default AI profiles");
            }
            entries.push(Arc::new(ConfiguredModel::new(kind, &spec.base_url, key.as_deref().map(String::as_str), &spec.model)?));
        }
        Ok(Self { entries, default: default.ok_or("Set exactly one default AI profile")? })
    }

    pub(crate) fn select(&self, mode: &str, route: Option<&ModelRoute>) -> Result<Arc<ConfiguredModel>, &'static str> {
        if let Some(route) = route {
            route.validate().map_err(|_| "Invalid AI route")?;
            if route.mode != mode { return Err("Invalid AI route"); }
            let kind = ProviderKind::parse(&route.provider).map_err(|_| "AI route provider unavailable")?;
            self.entries.iter().find(|entry| entry.kind == kind && entry.model == route.model)
                .cloned().ok_or("Configured AI route model unavailable")
        } else if mode == "chat" {
            Ok(self.entries[self.default].clone())
        } else {
            // Non-chat features must have an explicit route. Never send
            // terminal/reviewer content to an implicit default model.
            Err("AI task requires an explicit model route")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROFILES: &str = r#"[
      {"provider":"openai","model":"local","base_url":"http://127.0.0.1:8080/v1","default":true},
      {"provider":"ollama","model":"remote","base_url":"https://example.test","api_key_env":"WINKTERM_AI_KEY_REMOTE"}
    ]"#;

    fn key(name: &str) -> Result<Zeroizing<String>, &'static str> {
        if name == "WINKTERM_AI_KEY_REMOTE" { Ok(Zeroizing::new("fixture-only".into())) }
        else { Err("Missing AI profile key") }
    }

    #[test]
    fn exact_route_and_explicit_default() {
        let profiles = ModelProfiles::parse(PROFILES,key).unwrap();
        assert_eq!(profiles.select("chat",None).unwrap().model,"local");
        assert!(profiles.select("reviewer",None).is_err());
        let mut route = ModelRoute {mode:"reviewer".into(),provider:"ollama".into(),model:"remote".into(),approval:"read_only".into()};
        assert_eq!(profiles.select("reviewer",Some(&route)).unwrap().kind,ProviderKind::Ollama);
        assert!(profiles.select("chat",Some(&route)).is_err());
        route.mode = "chat".into();
        route.model = "missing".into();
        assert!(profiles.select("chat",Some(&route)).is_err());
        route.provider = "codex".into();
        assert!(profiles.select("chat",Some(&route)).is_err());
    }

    #[test]
    fn inventory_is_metadata_only_and_reports_unavailable_routes() {
        let profiles = ModelProfiles::parse(PROFILES,key).unwrap();
        let routes = vec![
            ModelRoute { mode:"chat".into(),provider:"openai".into(),model:"missing".into(),approval:"deny".into() },
            ModelRoute { mode:"reviewer".into(),provider:"ollama".into(),model:"remote".into(),approval:"read_only".into() },
        ];
        let value = serde_json::to_value(inventory(Some(&profiles), &routes)).unwrap();
        assert_eq!(value["enabled"], true);
        assert_eq!(value["models"][0],serde_json::json!({"provider":"openai","model":"local","is_default":true}));
        assert_eq!(value["routes"][0]["status"], "unavailable");
        assert!(value["routes"][0]["effective"].is_null());
        assert_eq!(value["routes"][1]["status"], "unconfigured");
        assert_eq!(value["routes"][4]["status"], "configured");
        assert_eq!(value["routes"][4]["implemented"], false);
        let encoded = value.to_string();
        for secret in ["fixture-only","example.test","127.0.0.1","WINKTERM_AI_KEY_REMOTE","base_url","api_key"] {
            assert!(!encoded.contains(secret));
        }
        let disabled = serde_json::to_value(inventory(None,&routes)).unwrap();
        assert_eq!(disabled["enabled"],false);
        assert_eq!(disabled["models"],serde_json::json!([]));
        assert_eq!(disabled["routes"][0]["status"],"disabled");
    }

    #[test]
    fn rejects_duplicates_ambiguous_defaults_and_untrusted_key_references() {
        for bad in [
            PROFILES.replace("\"default\":true","\"default\":false"),
            PROFILES.replace("\"model\":\"remote\"","\"model\":\"remote\",\"default\":true"),
            PROFILES.replace("\"provider\":\"ollama\",\"model\":\"remote\"","\"provider\":\"custom\",\"model\":\"local\""),
            PROFILES.replace("WINKTERM_AI_KEY_REMOTE","WINKTERM_WEB_ACCESS_KEY"),
            PROFILES.replace("WINKTERM_AI_KEY_REMOTE","WINKTERM_AI_KEY_"),
            PROFILES.replace("WINKTERM_AI_KEY_REMOTE","WINKTERM_AI_KEY_MISSING"),
            PROFILES.replace("\"api_key_env\":\"WINKTERM_AI_KEY_REMOTE\"","\"api_key\":\"plaintext\""),
        ] {
            assert!(ModelProfiles::parse(&bad,key).is_err());
        }
    }
}
