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
    pub(crate) reviewer_revision: Option<String>,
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
        RouteSummary { mode, implemented: matches!(mode, "chat" | "craft" | "ask" | "reviewer"), configured: configured.cloned(), effective, status }
    }).collect();
    ModelInventory { reviewer_revision: None, enabled: profiles.is_some(), models, routes }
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
    api_key_vault_id: Option<String>,
    #[serde(default)]
    default: bool,
}

pub(crate) struct ConfiguredModel {
    pub(crate) kind: ProviderKind,
    pub(crate) model: String,
    client: Option<Arc<ModelClient>>,
    vault: Option<crate::vault::AiKeyInfo>,
    desktop: Option<(Arc<crate::desktop_secrets::DesktopSecrets>,Option<String>,String,Arc<std::sync::atomic::AtomicI64>,i64)>,
}

impl ConfiguredModel {
    fn new(kind: ProviderKind, base: &str, key: Option<&str>, model: &str) -> Result<Self, &'static str> {
        if model.trim().is_empty() || model.len() > 160 || model.trim() != model ||
            model.chars().any(char::is_control) {
            return Err("Invalid AI model name");
        }
        if base.len() > 2048 { return Err("Invalid model base URL"); }
        Ok(Self { kind, model: model.to_owned(), client: Some(Arc::new(ModelClient::new(kind, base, key)?)), vault: None, desktop: None })
    }
    fn with_vault(kind: ProviderKind, base: &str, model: &str, id: String) -> Result<Self, &'static str> {
        let uuid = uuid::Uuid::parse_str(&id).map_err(|_| "Invalid AI vault UUID")?;
        if uuid.to_string() != id { return Err("AI vault UUID must be canonical"); }
        let info = crate::vault::AiKeyInfo { id, provider: kind.name().into(), model: model.into(), base_url: base.into() };
        info.validate().map_err(|_| "Invalid AI vault profile metadata")?;
        Ok(Self { kind, model: model.into(), client: None, vault: Some(info), desktop: None })
    }

    pub(crate) fn client_for(&self, store: &crate::storage::Store, lease: &crate::auth::ApiLease)
        -> anyhow::Result<Arc<ModelClient>>
    {
        if let Some((secrets,id,base,revision,expected))=&self.desktop{
            use std::sync::atomic::Ordering;
            lease.check()?;
            anyhow::ensure!(revision.load(Ordering::Acquire)==*expected,"Desktop model configuration changed");
            let key=id.as_ref().map(|id|secrets.get(id).map_err(anyhow::Error::msg)?.ok_or_else(||anyhow::anyhow!("Secure model credential missing"))).transpose()?;
            anyhow::ensure!(revision.load(Ordering::Acquire)==*expected,"Desktop model configuration changed");
            crate::desktop_ai::validate_base(base,key.is_some()).map_err(anyhow::Error::msg)?;
            return Ok(Arc::new(ModelClient::new(self.kind,base,key.as_ref().map(|k|k.as_str())).map_err(anyhow::Error::msg)?))
        }
        if let Some(client) = &self.client { return Ok(client.clone()); }
        let info = self.vault.as_ref().ok_or_else(|| anyhow::anyhow!("AI credential unavailable"))?;
        let secret = store.load_ai_key_checked(info, lease)?
            .ok_or_else(|| anyhow::anyhow!("AI credential unavailable"))?;
        Ok(Arc::new(ModelClient::new(self.kind, &info.base_url, Some(secret.as_str()))
            .map_err(anyhow::Error::msg)?))
    }
}

#[derive(Clone)]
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
            if spec.api_key_env.is_some() && spec.api_key_vault_id.is_some() {
                return Err("Choose one AI key source");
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
            let entry = if let Some(id) = spec.api_key_vault_id {
                if entries.iter().any(|entry| entry.vault.as_ref().is_some_and(|info| info.id == id)) {
                    return Err("Duplicate AI vault UUID");
                }
                ConfiguredModel::with_vault(kind, &spec.base_url, &spec.model, id)?
            } else {
                ConfiguredModel::new(kind, &spec.base_url, key.as_deref().map(String::as_str), &spec.model)?
            };
            entries.push(Arc::new(entry));
        }
        Ok(Self { entries, default: default.ok_or("Set exactly one default AI profile")? })
    }

    pub(crate) fn exact(&self, provider: &str, model: &str) -> Option<Arc<ConfiguredModel>> {
        self.entries.iter().find(|entry| entry.kind.name() == provider && entry.model == model).cloned()
    }

    pub(crate) fn vault_infos(&self) -> Vec<crate::vault::AiKeyInfo> {
        self.entries.iter().filter_map(|entry| entry.vault.clone()).collect()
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

/// Managed configuration contains only metadata, never raw or environment keys.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ManagedProfile {
    pub provider: String,
    pub model: String,
    pub base_url: String,
    #[serde(default)]
    pub default: bool,
    #[serde(default)]
    pub api_key_vault_id: Option<String>,
}

impl ModelProfiles {
    pub(crate) fn desktop(specs:&[crate::desktop_ai::DesktopProfile],secrets:Arc<crate::desktop_secrets::DesktopSecrets>,revision:Arc<std::sync::atomic::AtomicI64>,expected:i64)->Result<Option<Self>,&'static str>{
        if specs.is_empty(){return Ok(None)}
        let entries=specs.iter().map(|p|{
            let kind=ProviderKind::parse(&p.provider)?;
            Ok(Arc::new(ConfiguredModel{kind,model:p.model.clone(),client:None,vault:None,desktop:Some((secrets.clone(),p.credential_id.clone(),p.base_url.clone(),revision.clone(),expected))}))
        }).collect::<Result<Vec<_>,&'static str>>()?;
        let default=specs.iter().position(|p|p.default).ok_or("No desktop model default")?;
        Ok(Some(Self{entries,default}))
    }

    pub(crate) fn managed(specs: &[ManagedProfile]) -> Result<Option<Self>, &'static str> {
        if specs.is_empty() { return Ok(None); }
        for spec in specs {
            let kind = ProviderKind::parse(&spec.provider)?;
            if kind.name() != spec.provider { return Err("Use canonical provider name"); }
            if spec.base_url.trim() != spec.base_url || spec.base_url.chars().any(char::is_control) {
                return Err("Invalid model base URL");
            }
        }
        let encoded = serde_json::to_string(specs).map_err(|_| "Invalid AI profiles")?;
        Self::parse(&encoded, |_| Err("Environment keys are not allowed in managed profiles")).map(Some)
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
        assert_eq!(value["routes"][1]["implemented"], true);
        assert_eq!(value["routes"][2]["implemented"], true);
        assert_eq!(value["routes"][3]["implemented"], false);
        assert_eq!(value["routes"][4]["status"], "configured");
        assert_eq!(value["routes"][4]["implemented"], true);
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
    fn vault_profile_references_are_explicit_and_unique() {
        let spec = r#"[{"provider":"anthropic","model":"fixture","base_url":"https://example.test/v1",
            "api_key_vault_id":"11111111-1111-4111-8111-111111111111","default":true}]"#;
        let profiles = ModelProfiles::parse(spec,key).unwrap();
        assert_eq!(profiles.vault_infos().len(),1);
        assert!(profiles.select("chat",None).unwrap().client.is_none());
        assert!(ModelProfiles::parse(&spec.replace("\"default\":true",
            "\"default\":true,\"api_key_env\":\"WINKTERM_AI_KEY_REMOTE\""),key).is_err());
        assert!(ModelProfiles::parse(&spec.replace("https://example.test","http://192.168.1.20"),key).is_err());
        assert!(ModelProfiles::parse(&spec.replace("11111111-1111-4111-8111-111111111111","bad"),key).is_err());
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
