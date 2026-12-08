//! Immutable, controller-owned descriptors and strict JSON validation for Agent Worker Tools.
//!
//! This module deliberately has no dispatch, approval, or process-launch API.
//! A Worker proposal is untrusted input; the Controller must resolve a
//! descriptor and validate both parameters and results before later policy
//! and approval stages are allowed to act on it.

use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

pub const MAX_REGISTERED_TOOLS: usize = 128;
pub const MAX_TOOL_PAYLOAD_BYTES: usize = 256 * 1024;
pub const MAX_SCHEMA_NESTING: usize = 16;
pub const MAX_SCHEMA_FIELDS: usize = 128;
pub const MAX_SCHEMA_ARRAY_ITEMS: usize = 4096;
const MAX_TOOL_NAME_BYTES: usize = 128;
const MAX_DESCRIPTION_BYTES: usize = 512;
const MAX_IDENTIFIER_BYTES: usize = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolRiskClass {
    ReadOnly,
    Mutating,
    Sensitive,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolTargetKind {
    None,
    Workspace,
    LocalSession,
    SshSession,
    Host,
}

/// Recursive, closed-world JSON schema. Object properties not listed here
/// are rejected; there is intentionally no Any or additionalProperties mode.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ValueSchema {
    Null,
    Boolean,
    String {
        min_bytes: usize,
        max_bytes: usize,
        allowed_values: Option<BTreeSet<String>>,
    },
    Integer {
        min: i64,
        max: i64,
    },
    Number {
        min: f64,
        max: f64,
    },
    Array {
        items: Box<ValueSchema>,
        min_items: usize,
        max_items: usize,
    },
    Object {
        fields: BTreeMap<String, FieldSchema>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FieldSchema {
    required: bool,
    schema: ValueSchema,
}

impl FieldSchema {
    pub fn required(schema: ValueSchema) -> Self {
        Self { required: true, schema }
    }

    pub fn optional(schema: ValueSchema) -> Self {
        Self { required: false, schema }
    }

    pub fn is_required(&self) -> bool {
        self.required
    }

    pub fn schema(&self) -> &ValueSchema {
        &self.schema
    }
}

/// A bounded schema for one complete parameter or result JSON value.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PayloadSchema {
    root: ValueSchema,
    max_bytes: usize,
    max_depth: usize,
}

impl PayloadSchema {
    pub fn new(
        root: ValueSchema,
        max_bytes: usize,
        max_depth: usize,
    ) -> Result<Self, SchemaDefinitionError> {
        if max_bytes == 0 || max_bytes > MAX_TOOL_PAYLOAD_BYTES
            || max_depth == 0 || max_depth > MAX_SCHEMA_NESTING
        {
            return Err(SchemaDefinitionError::InvalidLimits);
        }
        let required_depth = root.validate_definition(0)?;
        if required_depth > max_depth {
            return Err(SchemaDefinitionError::SchemaTooDeep);
        }
        Ok(Self { root, max_bytes, max_depth })
    }

    pub fn max_bytes(&self) -> usize {
        self.max_bytes
    }

    pub fn max_depth(&self) -> usize {
        self.max_depth
    }

    pub fn root(&self) -> &ValueSchema {
        &self.root
    }

    pub fn validate(&self, value: &Value) -> Result<(), ValueValidationError> {
        let encoded = serde_json::to_vec(value)
            .map_err(|_| ValueValidationError::SerializationFailure)?;
        if encoded.len() > self.max_bytes {
            return Err(ValueValidationError::PayloadTooLarge);
        }
        validate_value(&self.root, value, "$", 0, self.max_depth)
    }

    fn is_object_root(&self) -> bool {
        matches!(&self.root, ValueSchema::Object { .. })
    }
}

impl ValueSchema {
    fn validate_definition(&self, depth: usize) -> Result<usize, SchemaDefinitionError> {
        if depth > MAX_SCHEMA_NESTING {
            return Err(SchemaDefinitionError::SchemaTooDeep);
        }
        match self {
            Self::Null | Self::Boolean => Ok(depth),
            Self::String { min_bytes, max_bytes, allowed_values } => {
                if *max_bytes == 0 || min_bytes > max_bytes {
                    return Err(SchemaDefinitionError::InvalidValueDefinition);
                }
                if let Some(values) = allowed_values {
                    if values.is_empty() || values.iter().any(|value| {
                        value.len() < *min_bytes || value.len() > *max_bytes
                    }) {
                        return Err(SchemaDefinitionError::InvalidValueDefinition);
                    }
                }
                Ok(depth)
            }
            Self::Integer { min, max } => {
                if min > max {
                    return Err(SchemaDefinitionError::InvalidValueDefinition);
                }
                Ok(depth)
            }
            Self::Number { min, max } => {
                if !min.is_finite() || !max.is_finite() || min > max {
                    return Err(SchemaDefinitionError::InvalidValueDefinition);
                }
                Ok(depth)
            }
            Self::Array { items, min_items, max_items } => {
                if min_items > max_items || *max_items > MAX_SCHEMA_ARRAY_ITEMS {
                    return Err(SchemaDefinitionError::InvalidValueDefinition);
                }
                items.validate_definition(depth + 1)
            }
            Self::Object { fields } => {
                if fields.len() > MAX_SCHEMA_FIELDS
                    || fields.keys().any(|name| !valid_field_name(name))
                {
                    return Err(SchemaDefinitionError::InvalidValueDefinition);
                }
                let mut maximum = depth;
                for field in fields.values() {
                    maximum = maximum.max(field.schema.validate_definition(depth + 1)?);
                }
                Ok(maximum)
            }
        }
    }
}

fn validate_value(
    schema: &ValueSchema,
    value: &Value,
    path: &str,
    depth: usize,
    max_depth: usize,
) -> Result<(), ValueValidationError> {
    if depth > max_depth {
        return Err(ValueValidationError::TooDeep { path: path.to_owned() });
    }

    match (schema, value) {
        (ValueSchema::Null, Value::Null) | (ValueSchema::Boolean, Value::Bool(_)) => Ok(()),
        (ValueSchema::String { min_bytes, max_bytes, allowed_values }, Value::String(text)) => {
            if text.len() < *min_bytes || text.len() > *max_bytes {
                return Err(ValueValidationError::InvalidValue {
                    path: path.to_owned(),
                    reason: "string byte length is outside the allowed range",
                });
            }
            if allowed_values.as_ref().is_some_and(|values| !values.contains(text)) {
                return Err(ValueValidationError::InvalidValue {
                    path: path.to_owned(),
                    reason: "string is not an allowed value",
                });
            }
            Ok(())
        }
        (ValueSchema::Integer { min, max }, Value::Number(number)) => {
            match number.as_i64() {
                Some(number) if number >= *min && number <= *max => Ok(()),
                _ => Err(ValueValidationError::InvalidValue {
                    path: path.to_owned(),
                    reason: "expected an integer within the allowed range",
                }),
            }
        }
        (ValueSchema::Number { min, max }, Value::Number(number)) => {
            match number.as_f64() {
                Some(number) if number.is_finite() && number >= *min && number <= *max => Ok(()),
                _ => Err(ValueValidationError::InvalidValue {
                    path: path.to_owned(),
                    reason: "expected a number within the allowed range",
                }),
            }
        }
        (ValueSchema::Array { items, min_items, max_items }, Value::Array(values)) => {
            if values.len() < *min_items || values.len() > *max_items {
                return Err(ValueValidationError::InvalidValue {
                    path: path.to_owned(),
                    reason: "array length is outside the allowed range",
                });
            }
            for (index, item) in values.iter().enumerate() {
                validate_value(items, item, &format!("{path}[{index}]"), depth + 1, max_depth)?;
            }
            Ok(())
        }
        (ValueSchema::Object { fields }, Value::Object(values)) => {
            for key in values.keys() {
                if !fields.contains_key(key) {
                    return Err(ValueValidationError::UnknownField {
                        path: format!("{path}.{key}"),
                    });
                }
            }
            for (key, field) in fields {
                let field_path = format!("{path}.{key}");
                match values.get(key) {
                    Some(field_value) => validate_value(
                        &field.schema, field_value, &field_path, depth + 1, max_depth,
                    )?,
                    None if field.required => {
                        return Err(ValueValidationError::MissingField { path: field_path });
                    }
                    None => {}
                }
            }
            Ok(())
        }
        (ValueSchema::Null, _) => Err(ValueValidationError::WrongType {
            path: path.to_owned(), expected: "null",
        }),
        (ValueSchema::Boolean, _) => Err(ValueValidationError::WrongType {
            path: path.to_owned(), expected: "boolean",
        }),
        (ValueSchema::String { .. }, _) => Err(ValueValidationError::WrongType {
            path: path.to_owned(), expected: "string",
        }),
        (ValueSchema::Integer { .. }, _) => Err(ValueValidationError::WrongType {
            path: path.to_owned(), expected: "integer",
        }),
        (ValueSchema::Number { .. }, _) => Err(ValueValidationError::WrongType {
            path: path.to_owned(), expected: "number",
        }),
        (ValueSchema::Array { .. }, _) => Err(ValueValidationError::WrongType {
            path: path.to_owned(), expected: "array",
        }),
        (ValueSchema::Object { .. }, _) => Err(ValueValidationError::WrongType {
            path: path.to_owned(), expected: "object",
        }),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SchemaDefinitionError {
    InvalidLimits,
    InvalidValueDefinition,
    SchemaTooDeep,
}

impl fmt::Display for SchemaDefinitionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidLimits => write!(f, "invalid schema payload or depth limits"),
            Self::InvalidValueDefinition => write!(f, "invalid value schema definition"),
            Self::SchemaTooDeep => write!(f, "schema exceeds the maximum nesting depth"),
        }
    }
}

impl std::error::Error for SchemaDefinitionError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValueValidationError {
    PayloadTooLarge,
    TooDeep { path: String },
    MissingField { path: String },
    UnknownField { path: String },
    WrongType { path: String, expected: &'static str },
    InvalidValue { path: String, reason: &'static str },
    SerializationFailure,
}

impl fmt::Display for ValueValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PayloadTooLarge => write!(f, "tool payload exceeds its byte limit"),
            Self::TooDeep { path } => write!(f, "value at {path} exceeds the nesting limit"),
            Self::MissingField { path } => write!(f, "required field {path} is missing"),
            Self::UnknownField { path } => write!(f, "unknown field {path}"),
            Self::WrongType { path, expected } => write!(f, "value at {path} must be {expected}"),
            Self::InvalidValue { path, reason } => write!(f, "invalid value at {path}: {reason}"),
            Self::SerializationFailure => write!(f, "tool payload could not be serialized"),
        }
    }
}

impl std::error::Error for ValueValidationError {}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ToolDescriptor {
    tool_name: String,
    schema_version: u32,
    description: String,
    risk_class: ToolRiskClass,
    target_kind: ToolTargetKind,
    required_capabilities: BTreeSet<String>,
    policy_key: String,
    adapter_id: String,
    parameters: PayloadSchema,
    result: PayloadSchema,
}

impl ToolDescriptor {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        tool_name: impl Into<String>,
        schema_version: u32,
        description: impl Into<String>,
        risk_class: ToolRiskClass,
        target_kind: ToolTargetKind,
        required_capabilities: BTreeSet<String>,
        policy_key: impl Into<String>,
        adapter_id: impl Into<String>,
        parameters: PayloadSchema,
        result: PayloadSchema,
    ) -> Result<Self, DescriptorError> {
        let tool_name = tool_name.into();
        let description = description.into();
        let policy_key = policy_key.into();
        let adapter_id = adapter_id.into();

        if !valid_tool_name(&tool_name) {
            return Err(DescriptorError::InvalidToolName);
        }
        if schema_version == 0 {
            return Err(DescriptorError::InvalidSchemaVersion);
        }
        if description.trim().is_empty() || description.len() > MAX_DESCRIPTION_BYTES
            || description.chars().any(char::is_control)
        {
            return Err(DescriptorError::InvalidDescription);
        }
        if !valid_tool_name(&policy_key) {
            return Err(DescriptorError::InvalidPolicyKey);
        }
        if !valid_tool_name(&adapter_id) {
            return Err(DescriptorError::InvalidAdapterId);
        }
        if required_capabilities.len() > 64
            || required_capabilities.iter().any(|capability| !valid_identifier(capability))
        {
            return Err(DescriptorError::InvalidCapability);
        }
        if !parameters.is_object_root() {
            return Err(DescriptorError::ParametersMustBeObject);
        }

        Ok(Self {
            tool_name,
            schema_version,
            description,
            risk_class,
            target_kind,
            required_capabilities,
            policy_key,
            adapter_id,
            parameters,
            result,
        })
    }

    pub fn tool_name(&self) -> &str { &self.tool_name }
    pub fn schema_version(&self) -> u32 { self.schema_version }
    pub fn description(&self) -> &str { &self.description }
    pub fn risk_class(&self) -> ToolRiskClass { self.risk_class }
    pub fn target_kind(&self) -> ToolTargetKind { self.target_kind }
    pub fn required_capabilities(&self) -> &BTreeSet<String> { &self.required_capabilities }
    pub fn policy_key(&self) -> &str { &self.policy_key }
    pub fn adapter_id(&self) -> &str { &self.adapter_id }
    pub fn parameter_schema(&self) -> &PayloadSchema { &self.parameters }
    pub fn result_schema(&self) -> &PayloadSchema { &self.result }

    pub fn validate_parameters(&self, parameters: &Value) -> Result<(), ValueValidationError> {
        self.parameters.validate(parameters)
    }

    pub fn validate_result(&self, result: &Value) -> Result<(), ValueValidationError> {
        self.result.validate(result)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DescriptorError {
    InvalidToolName,
    InvalidSchemaVersion,
    InvalidDescription,
    InvalidPolicyKey,
    InvalidAdapterId,
    InvalidCapability,
    ParametersMustBeObject,
}

impl fmt::Display for DescriptorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidToolName => write!(f, "invalid namespaced tool name"),
            Self::InvalidSchemaVersion => write!(f, "tool schema version must be positive"),
            Self::InvalidDescription => write!(f, "invalid tool description"),
            Self::InvalidPolicyKey => write!(f, "invalid namespaced policy key"),
            Self::InvalidAdapterId => write!(f, "invalid namespaced adapter identifier"),
            Self::InvalidCapability => write!(f, "invalid or excessive capability identifiers"),
            Self::ParametersMustBeObject => write!(f, "tool parameters must use an object schema"),
        }
    }
}

impl std::error::Error for DescriptorError {}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct ToolKey {
    name: String,
    schema_version: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegistryRevision([u8; 32]);

impl RegistryRevision {
    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    pub fn to_hex(self) -> String {
        self.0.iter().map(|byte| format!("{byte:02x}")).collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegistryError {
    InvalidToolName,
    UnknownTool,
    UnsupportedSchemaVersion,
    DuplicateTool,
    TooManyTools,
}

impl fmt::Display for RegistryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidToolName => write!(f, "invalid namespaced tool name"),
            Self::UnknownTool => write!(f, "unknown managed tool"),
            Self::UnsupportedSchemaVersion => write!(f, "unsupported managed tool schema version"),
            Self::DuplicateTool => write!(f, "duplicate managed tool and schema version"),
            Self::TooManyTools => write!(f, "managed tool registry capacity exhausted"),
        }
    }
}

impl std::error::Error for RegistryError {}

/// Immutable registry snapshot. It has no public registration or mutation
/// methods; production descriptors are supplied only by reviewed built-ins.
#[derive(Debug, Clone, PartialEq)]
pub struct ManagedToolRegistry {
    entries: BTreeMap<ToolKey, ToolDescriptor>,
    revision: RegistryRevision,
}

impl Default for ManagedToolRegistry {
    fn default() -> Self {
        Self::builtins()
    }
}

impl ManagedToolRegistry {
    /// The current increment intentionally registers no executable Worker
    /// Tools. Later reviewed built-ins can be added without opening dynamic
    /// Worker-controlled registration.
    pub fn builtins() -> Self {
        Self::from_builtins(std::iter::empty())
            .expect("the empty built-in registry is valid")
    }

    pub fn is_empty(&self) -> bool { self.entries.is_empty() }
    pub fn len(&self) -> usize { self.entries.len() }
    pub fn revision(&self) -> RegistryRevision { self.revision }

    pub fn iter(&self) -> impl Iterator<Item = &ToolDescriptor> {
        self.entries.values()
    }

    pub fn resolve(
        &self,
        tool_name: &str,
        schema_version: u32,
    ) -> Result<&ToolDescriptor, RegistryError> {
        if !valid_tool_name(tool_name) {
            return Err(RegistryError::InvalidToolName);
        }
        let key = ToolKey { name: tool_name.to_owned(), schema_version };
        if let Some(descriptor) = self.entries.get(&key) {
            return Ok(descriptor);
        }
        if self.entries.keys().any(|registered| registered.name == tool_name) {
            Err(RegistryError::UnsupportedSchemaVersion)
        } else {
            Err(RegistryError::UnknownTool)
        }
    }

    pub(crate) fn from_builtins(
        descriptors: impl IntoIterator<Item = ToolDescriptor>,
    ) -> Result<Self, RegistryError> {
        let mut entries = BTreeMap::new();
        for descriptor in descriptors {
            let key = ToolKey {
                name: descriptor.tool_name.clone(),
                schema_version: descriptor.schema_version,
            };
            if entries.contains_key(&key) {
                return Err(RegistryError::DuplicateTool);
            }
            if entries.len() >= MAX_REGISTERED_TOOLS {
                return Err(RegistryError::TooManyTools);
            }
            entries.insert(key, descriptor);
        }

        // BTreeMap ordering plus deterministic schema fields makes this
        // revision stable across process restarts and insertion order.
        let descriptors: Vec<&ToolDescriptor> = entries.values().collect();
        let encoded = serde_json::to_vec(&descriptors)
            .expect("managed tool descriptors are always serializable");
        let mut digest = Sha256::new();
        digest.update(b"winkterm-managed-tool-registry-v1\0");
        digest.update(encoded);
        let revision = RegistryRevision(digest.finalize().into());

        Ok(Self { entries, revision })
    }
}

fn valid_tool_name(value: &str) -> bool {
    if value.is_empty() || value.len() > MAX_TOOL_NAME_BYTES {
        return false;
    }
    let mut parts = value.split('.');
    let mut count = 0;
    for part in &mut parts {
        count += 1;
        let mut bytes = part.bytes();
        if !bytes.next().is_some_and(|first| first.is_ascii_lowercase()) {
            return false;
        }
        if !bytes.all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'-')) {
            return false;
        }
    }
    count >= 2
}

fn valid_identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_IDENTIFIER_BYTES
        && value.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'))
}

fn valid_field_name(value: &str) -> bool {
    if value.is_empty() || value.len() > MAX_IDENTIFIER_BYTES {
        return false;
    }
    let mut bytes = value.bytes();
    bytes.next().is_some_and(|first| first.is_ascii_alphabetic() || first == b'_')
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn read_text_descriptor(version: u32) -> ToolDescriptor {
        let mut parameters = BTreeMap::new();
        parameters.insert(
            "path".into(),
            FieldSchema::required(ValueSchema::String {
                min_bytes: 1,
                max_bytes: 4096,
                allowed_values: None,
            }),
        );
        parameters.insert(
            "encoding".into(),
            FieldSchema::optional(ValueSchema::String {
                min_bytes: 1,
                max_bytes: 16,
                allowed_values: Some(["utf-8".to_owned(), "ascii".to_owned()].into_iter().collect()),
            }),
        );

        let mut result_fields = BTreeMap::new();
        result_fields.insert(
            "content".into(),
            FieldSchema::required(ValueSchema::String {
                min_bytes: 0,
                max_bytes: 8192,
                allowed_values: None,
            }),
        );
        result_fields.insert(
            "bytes".into(),
            FieldSchema::required(ValueSchema::Integer { min: 0, max: 8192 }),
        );

        ToolDescriptor::new(
            "filesystem.read_text",
            version,
            "Read a bounded text file from the controller-resolved workspace.",
            ToolRiskClass::ReadOnly,
            ToolTargetKind::Workspace,
            ["workspace.read".to_owned()].into_iter().collect(),
            "tools.filesystem.read_text",
            "filesystem.read_text",
            PayloadSchema::new(ValueSchema::Object { fields: parameters }, 8192, 2).unwrap(),
            PayloadSchema::new(ValueSchema::Object { fields: result_fields }, 16384, 2).unwrap(),
        ).unwrap()
    }

    fn registry() -> ManagedToolRegistry {
        ManagedToolRegistry::from_builtins([read_text_descriptor(1)]).unwrap()
    }

    #[test]
    fn built_in_registry_is_empty_until_a_tool_is_reviewed() {
        let registry = ManagedToolRegistry::builtins();
        assert!(registry.is_empty());
        assert_eq!(registry.len(), 0);
        assert_eq!(registry.iter().count(), 0);
        assert_eq!(registry.revision().to_hex().len(), 64);
    }

    #[test]
    fn exact_name_and_schema_version_are_required() {
        let registry = registry();
        let descriptor = registry.resolve("filesystem.read_text", 1).unwrap();
        assert_eq!(descriptor.tool_name(), "filesystem.read_text");
        assert_eq!(descriptor.schema_version(), 1);
        assert_eq!(descriptor.risk_class(), ToolRiskClass::ReadOnly);
        assert_eq!(descriptor.target_kind(), ToolTargetKind::Workspace);
        assert_eq!(descriptor.adapter_id(), "filesystem.read_text");
        assert_eq!(registry.resolve("filesystem.unknown", 1), Err(RegistryError::UnknownTool));
        assert_eq!(registry.resolve("filesystem.read_text", 2), Err(RegistryError::UnsupportedSchemaVersion));
        assert_eq!(registry.resolve("terminal_exec", 1), Err(RegistryError::InvalidToolName));
    }

    #[test]
    fn duplicate_and_excessive_registry_entries_are_rejected() {
        assert_eq!(
            ManagedToolRegistry::from_builtins([read_text_descriptor(1), read_text_descriptor(1)]),
            Err(RegistryError::DuplicateTool),
        );
        let descriptors = (1..=MAX_REGISTERED_TOOLS as u32 + 1).map(read_text_descriptor);
        assert_eq!(
            ManagedToolRegistry::from_builtins(descriptors),
            Err(RegistryError::TooManyTools),
        );
    }

    #[test]
    fn registry_revision_is_stable_and_changes_with_schema_version() {
        let first = ManagedToolRegistry::from_builtins([
            read_text_descriptor(1),
            read_text_descriptor(2),
        ]).unwrap();
        let second = ManagedToolRegistry::from_builtins([
            read_text_descriptor(2),
            read_text_descriptor(1),
        ]).unwrap();
        let changed = ManagedToolRegistry::from_builtins([read_text_descriptor(2)]).unwrap();
        assert_eq!(first.revision(), second.revision());
        assert_ne!(first.revision(), changed.revision());
    }

    #[test]
    fn parameter_validation_accepts_only_the_declared_shape() {
        let registry = registry();
        let descriptor = registry.resolve("filesystem.read_text", 1).unwrap();
        let valid = json!({"path":"README.md","encoding":"utf-8"});
        assert!(descriptor.validate_parameters(&valid).is_ok());
        assert!(descriptor.validate_parameters(&json!({"path":"README.md"})).is_ok());

        assert!(matches!(
            descriptor.validate_parameters(&json!({"encoding":"utf-8"})),
            Err(ValueValidationError::MissingField { .. })
        ));
        assert!(matches!(
            descriptor.validate_parameters(&json!({"path":"README.md","approved":true})),
            Err(ValueValidationError::UnknownField { .. })
        ));
        assert!(matches!(
            descriptor.validate_parameters(&json!({"path":42})),
            Err(ValueValidationError::WrongType { .. })
        ));
        assert!(descriptor.validate_parameters(&json!({"path":"README.md","encoding":"utf-16"})).is_err());
        assert!(descriptor.validate_parameters(&json!({"path":""})).is_err());
        assert!(descriptor.validate_parameters(&json!({"path":"x".repeat(4097)})).is_err());
    }

    #[test]
    fn result_validation_is_separate_and_strict() {
        let registry = registry();
        let descriptor = registry.resolve("filesystem.read_text", 1).unwrap();
        assert!(descriptor.validate_result(&json!({"content":"hello","bytes":5})).is_ok());
        assert!(descriptor.validate_result(&json!({"content":"hello","bytes":9000})).is_err());
        assert!(descriptor.validate_result(&json!({"content":"hello"})).is_err());
        assert!(descriptor.validate_result(&json!({"content":"hello","bytes":5,"secret":"x"})).is_err());
    }

    #[test]
    fn nested_array_and_payload_limits_are_enforced() {
        let schema = PayloadSchema::new(
            ValueSchema::Object {
                fields: [(
                    "items".to_owned(),
                    FieldSchema::required(ValueSchema::Array {
                        items: Box::new(ValueSchema::Integer { min: 1, max: 3 }),
                        min_items: 1,
                        max_items: 2,
                    }),
                )].into(),
            },
            32,
            2,
        ).unwrap();
        assert!(schema.validate(&json!({"items":[1,2]})).is_ok());
        assert!(schema.validate(&json!({"items":[1,2,3]})).is_err());
        assert!(schema.validate(&json!({"items":[1,4]})).is_err());
        assert!(schema.validate(&json!({"items":[]})).is_err());

        let small = PayloadSchema::new(
            ValueSchema::Object {
                fields: [(
                    "value".to_owned(),
                    FieldSchema::required(ValueSchema::String {
                        min_bytes: 0,
                        max_bytes: 128,
                        allowed_values: None,
                    }),
                )].into(),
            },
            16,
            1,
        ).unwrap();
        assert_eq!(
            small.validate(&json!({"value":"x".repeat(32)})),
            Err(ValueValidationError::PayloadTooLarge),
        );
    }

    #[test]
    fn schema_definitions_reject_invalid_bounds_and_depth() {
        assert_eq!(
            PayloadSchema::new(ValueSchema::Boolean, 0, 1),
            Err(SchemaDefinitionError::InvalidLimits),
        );
        assert_eq!(
            PayloadSchema::new(
                ValueSchema::String { min_bytes: 5, max_bytes: 2, allowed_values: None },
                32,
                1,
            ),
            Err(SchemaDefinitionError::InvalidValueDefinition),
        );
        assert_eq!(
            PayloadSchema::new(
                ValueSchema::Object {
                    fields: [(
                        "nested".to_owned(),
                        FieldSchema::required(ValueSchema::Object {
                            fields: [(
                                "flag".to_owned(),
                                FieldSchema::required(ValueSchema::Boolean),
                            )].into(),
                        }),
                    )].into(),
                },
                32,
                1,
            ),
            Err(SchemaDefinitionError::SchemaTooDeep),
        );
        assert!(PayloadSchema::new(
            ValueSchema::Number { min: f64::NAN, max: 1.0 },
            32,
            1,
        ).is_err());
    }

    #[test]
    fn descriptor_rejects_untrusted_or_incomplete_metadata() {
        let good = read_text_descriptor(1);
        assert!(ToolDescriptor::new(
            "terminal_exec",
            1,
            "bad un-namespaced name",
            ToolRiskClass::Mutating,
            ToolTargetKind::LocalSession,
            BTreeSet::new(),
            "tools.terminal.exec",
            "terminal.exec",
            good.parameter_schema().clone(),
            good.result_schema().clone(),
        ).is_err());
        assert!(ToolDescriptor::new(
            "filesystem.read_text",
            0,
            "Read file",
            ToolRiskClass::ReadOnly,
            ToolTargetKind::Workspace,
            BTreeSet::new(),
            "tools.filesystem.read_text",
            "filesystem.read_text",
            good.parameter_schema().clone(),
            good.result_schema().clone(),
        ).is_err());
        assert!(ToolDescriptor::new(
            "filesystem.read_text",
            1,
            "bad\ndescription",
            ToolRiskClass::ReadOnly,
            ToolTargetKind::Workspace,
            BTreeSet::new(),
            "tools.filesystem.read_text",
            "filesystem.read_text",
            good.parameter_schema().clone(),
            good.result_schema().clone(),
        ).is_err());
    }
}


/// M3.2d.4e-R03: pure, fail-closed policy evaluation. A decision is
/// evidence only; it is not an approval, capability grant or dispatch token.
pub mod policy {
    use super::*;

    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
    #[serde(rename_all = "snake_case")]
    pub enum PolicyMode {
        Deny,
        ReadOnly,
        Ask,
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum PolicyDecision {
        Denied,
        ReadOnlyEligible,
        ApprovalRequired,
    }

    /// Effective inputs for one policy key, resolved by the Controller.
    /// Missing global policy fails closed; missing narrower overrides inherit.
    /// Only the administrator-controlled global policy may enable sensitive
    /// tools. These inputs must never be taken from Worker payloads.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize)]
    pub struct PolicySnapshot {
        policy_key: String,
        global: Option<PolicyMode>,
        workspace: Option<PolicyMode>,
        agent: Option<PolicyMode>,
        sensitive_enabled: bool,
        generation: u64,
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct PolicyRevision([u8; 32]);

    impl PolicyRevision {
        pub fn as_bytes(&self) -> &[u8; 32] {
            &self.0
        }
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct PolicyEvaluation {
        registry_revision: RegistryRevision,
        policy_revision: PolicyRevision,
        decision: PolicyDecision,
    }

    impl PolicyEvaluation {
        pub fn decision(&self) -> PolicyDecision {
            self.decision
        }

        pub fn registry_revision(&self) -> RegistryRevision {
            self.registry_revision
        }

        pub fn policy_revision(&self) -> PolicyRevision {
            self.policy_revision
        }
    }

    impl PolicySnapshot {
        /// The generation must change on every committed policy update,
        /// including an update that restores the previous rule values.
        /// No persistence or generation allocator is provided in R03.
        pub fn new(
            policy_key: &str,
            global: Option<PolicyMode>,
            workspace: Option<PolicyMode>,
            agent: Option<PolicyMode>,
            sensitive_enabled: bool,
            generation: u64,
        ) -> Option<Self> {
            if !valid_tool_name(policy_key) || generation == 0 {
                return None;
            }
            Some(Self {
                policy_key: policy_key.to_owned(),
                global,
                workspace,
                agent,
                sensitive_enabled,
                generation,
            })
        }

        pub fn revision(&self) -> PolicyRevision {
            let mut digest = Sha256::new();
            digest.update(b"winkterm-managed-tool-policy-v1\0");
            digest.update(
                serde_json::to_vec(self).expect("policy snapshot is serializable"),
            );
            PolicyRevision(digest.finalize().into())
        }

        /// Resolve exact registered descriptor; never trust Worker risk,
        /// policy key or schema metadata. A narrower rule cannot broaden
        /// the global rule, and an explicit deny at any scope wins.
        pub fn evaluate(
            &self,
            registry: &ManagedToolRegistry,
            tool_name: &str,
            schema_version: u32,
        ) -> PolicyEvaluation {
            let decision = match registry.resolve(tool_name, schema_version) {
                Ok(descriptor) if descriptor.policy_key() == self.policy_key => {
                    self.evaluate_risk(descriptor.risk_class())
                }
                _ => PolicyDecision::Denied,
            };
            PolicyEvaluation {
                registry_revision: registry.revision(),
                policy_revision: self.revision(),
                decision,
            }
        }

        fn evaluate_risk(&self, risk: ToolRiskClass) -> PolicyDecision {
            let Some(global) = self.global else {
                return PolicyDecision::Denied;
            };
            let modes = [Some(global), self.workspace, self.agent];
            if modes.contains(&Some(PolicyMode::Deny)) {
                return PolicyDecision::Denied;
            }
            if risk == ToolRiskClass::ReadOnly {
                return PolicyDecision::ReadOnlyEligible;
            }
            if modes.contains(&Some(PolicyMode::ReadOnly)) {
                return PolicyDecision::Denied;
            }
            if risk == ToolRiskClass::Sensitive && !self.sensitive_enabled {
                return PolicyDecision::Denied;
            }
            PolicyDecision::ApprovalRequired
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn registry(risk: ToolRiskClass, version: u32) -> ManagedToolRegistry {
            let schema = PayloadSchema::new(
                ValueSchema::Object {
                    fields: BTreeMap::new(),
                },
                64,
                1,
            )
            .unwrap();
            let descriptor = ToolDescriptor::new(
                "fixture.operation",
                version,
                "Policy fixture only",
                risk,
                ToolTargetKind::None,
                BTreeSet::new(),
                "tools.fixture.operation",
                "fixture.operation",
                schema.clone(),
                schema,
            )
            .unwrap();
            ManagedToolRegistry::from_builtins([descriptor]).unwrap()
        }

        fn snapshot(
            global: Option<PolicyMode>,
            workspace: Option<PolicyMode>,
            agent: Option<PolicyMode>,
            sensitive: bool,
            generation: u64,
        ) -> PolicySnapshot {
            PolicySnapshot::new(
                "tools.fixture.operation",
                global,
                workspace,
                agent,
                sensitive,
                generation,
            )
            .unwrap()
        }

        #[test]
        fn complete_scope_and_risk_matrix() {
            use PolicyDecision::*;
            use PolicyMode::*;
            use ToolRiskClass::{Mutating, Sensitive};
            let modes = [None, Some(Deny), Some(ReadOnly), Some(Ask)];
            for global in modes {
                for workspace in modes {
                    for agent in modes {
                        for sensitive in [false, true] {
                            for risk in [ToolRiskClass::ReadOnly, Mutating, Sensitive] {
                                let policy = snapshot(global, workspace, agent, sensitive, 1);
                                let rules = [global, workspace, agent];
                                let expected = if global.is_none()
                                    || rules.contains(&Some(Deny))
                                {
                                    Denied
                                } else {
                                    match risk {
                                        ToolRiskClass::ReadOnly => ReadOnlyEligible,
                                        Mutating if !rules.contains(&Some(PolicyMode::ReadOnly)) => {
                                            ApprovalRequired
                                        }
                                        Sensitive
                                            if sensitive
                                                && !rules.contains(&Some(PolicyMode::ReadOnly)) =>
                                        {
                                            ApprovalRequired
                                        }
                                        _ => Denied,
                                    }
                                };
                                assert_eq!(
                                    policy.evaluate(&registry(risk, 1), "fixture.operation", 1).decision(),
                                    expected,
                                );
                            }
                        }
                    }
                }
            }
        }

        #[test]
        fn unknown_version_key_and_empty_registry_are_denied() {
            let policy = snapshot(Some(PolicyMode::Ask), None, None, true, 1);
            let registry = registry(ToolRiskClass::ReadOnly, 1);
            for (name, version) in [("fixture.unknown", 1), ("fixture.operation", 2)] {
                assert_eq!(policy.evaluate(&registry, name, version).decision(), PolicyDecision::Denied);
            }
            let wrong_key = PolicySnapshot::new(
                "tools.fixture.other", Some(PolicyMode::Ask), None, None, true, 1,
            ).unwrap();
            assert_eq!(wrong_key.evaluate(&registry, "fixture.operation", 1).decision(), PolicyDecision::Denied);
            assert_eq!(policy.evaluate(&ManagedToolRegistry::builtins(), "fixture.operation", 1).decision(), PolicyDecision::Denied);
        }

        #[test]
        fn revisions_change_on_rule_generation_and_registry_changes() {
            let first = snapshot(Some(PolicyMode::Ask), None, None, false, 1);
            let changed = snapshot(Some(PolicyMode::Ask), Some(PolicyMode::Deny), None, false, 2);
            let restored = snapshot(Some(PolicyMode::Ask), None, None, false, 3);
            let enabled = snapshot(Some(PolicyMode::Ask), None, None, true, 1);
            assert_eq!(first.revision(), first.clone().revision());
            assert_ne!(first.revision(), changed.revision());
            assert_ne!(first.revision(), restored.revision());
            assert_ne!(first.revision(), enabled.revision());
            let a = first.evaluate(&registry(ToolRiskClass::ReadOnly, 1), "fixture.operation", 1);
            let b = first.evaluate(&registry(ToolRiskClass::ReadOnly, 2), "fixture.operation", 2);
            assert_eq!(a.policy_revision(), b.policy_revision());
            assert_ne!(a.registry_revision(), b.registry_revision());
            assert_eq!(a.policy_revision(), first.revision());
        }

        #[test]
        fn invalid_policy_key_or_generation_is_rejected() {
            assert!(PolicySnapshot::new("invalid", None, None, None, false, 1).is_none());
            assert!(PolicySnapshot::new("tools.fixture.operation", None, None, None, false, 0).is_none());
        }
    }
}


/// M3.2d.4e-R04: controller-owned, single-slot approval primitive.
/// No HTTP/IPC routes, live credential resolver, UI or adapter dispatch are
/// connected. The Controller must supply authenticated current context and
/// live policy; Worker messages must never construct this authority.
pub mod approval {
    use super::policy::{PolicyDecision, PolicyEvaluation, PolicySnapshot};
    use super::*;
    use std::time::{Duration, Instant};
    use uuid::Uuid;

    pub const APPROVAL_TTL: Duration = Duration::from_secs(60);

    /// These identifiers are resolved by the Controller, not deserialized
    /// from the proposal. Credential generation is an opaque non-secret ID.
    #[derive(Clone, PartialEq, Eq, Serialize)]
    pub struct ApprovalContext {
        pub principal: String,
        pub credential_generation: String,
        pub agent_id: String,
        pub worker_id: String,
        pub run_id: String,
        pub task_id: String,
        pub request_id: String,
        pub workspace_id: String,
        pub target_kind: ToolTargetKind,
        pub target_id: Option<String>,
        pub target_instance: Option<String>,
        pub approval_surface_id: String,
    }

    impl ApprovalContext {
        fn valid(&self) -> bool {
            [
                &self.principal,
                &self.credential_generation,
                &self.agent_id,
                &self.worker_id,
                &self.run_id,
                &self.task_id,
                &self.request_id,
                &self.workspace_id,
                &self.approval_surface_id,
            ]
            .iter()
            .all(|value| valid_identifier(value))
                && match self.target_kind {
                    ToolTargetKind::None => {
                        self.target_id.is_none() && self.target_instance.is_none()
                    }
                    _ => {
                        self.target_id.as_deref().is_some_and(valid_identifier)
                            && self.target_instance.as_deref().is_some_and(valid_identifier)
                    }
                }
        }
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    pub struct ApprovalDigest([u8; 32]);

    impl ApprovalDigest {
        pub fn to_hex(self) -> String {
            self.0.iter().map(|byte| format!("{byte:02x}")).collect()
        }
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum ApprovalError {
        InvalidContext,
        InvalidProposal,
        NotApprovalEligible,
        SurfaceUnavailable,
        AlreadyPending,
        InvalidDeadline,
        NoPending,
        Mismatch,
        Invalidated,
    }

    // Only validated, canonicalized values are retained. No raw access key
    // or Worker-selected target metadata enters this record.
    struct Request {
        context: ApprovalContext,
        tool_name: String,
        schema_version: u32,
        parameters: Value,
        evaluation: PolicyEvaluation,
    }

    fn canonical_value(value: Value) -> Value {
        match value {
            Value::Object(fields) => {
                let sorted: BTreeMap<_, _> = fields.into_iter().collect();
                Value::Object(
                    sorted
                        .into_iter()
                        .map(|(key, value)| (key, canonical_value(value)))
                        .collect(),
                )
            }
            Value::Array(items) => Value::Array(items.into_iter().map(canonical_value).collect()),
            other => other,
        }
    }

    struct Pending {
        id: Uuid,
        digest: ApprovalDigest,
        request: Request,
        deadline: Instant,
    }

    impl Pending {
        fn matches_live(
            &self,
            current: &ApprovalContext,
            registry: &ManagedToolRegistry,
            policy: &PolicySnapshot,
            surface_available: bool,
            now: Instant,
        ) -> bool {
            surface_available
                && now < self.deadline
                && &self.request.context == current
                && policy.evaluate(
                    registry,
                    &self.request.tool_name,
                    self.request.schema_version,
                ) == self.request.evaluation
        }
    }

    /// Borrowed complete request for the trusted approval surface. Never
    /// send this notice to the Worker. A UI must not approve a truncated or
    /// ambiguous rendering; the UI itself is a later integration task.
    pub struct ApprovalNotice<'a> {
        pub id: Uuid,
        pub digest: ApprovalDigest,
        pub context: &'a ApprovalContext,
        pub tool_name: &'a str,
        pub schema_version: u32,
        pub parameters: &'a Value,
        pub description: &'a str,
        pub risk: ToolRiskClass,
        pub expires_in: Duration,
    }

    /// Non-cloneable, one-use evidence, not a dispatch token. No constructor
    /// is exposed. Recheck live context/policy/deadline before consuming it.
    pub struct ApprovedRequest(Pending);

    pub struct ValidatedRequest(Request);

    impl ValidatedRequest {
        pub fn context(&self) -> &ApprovalContext {
            &self.0.context
        }

        pub fn tool_name(&self) -> &str {
            &self.0.tool_name
        }

        pub fn schema_version(&self) -> u32 {
            self.0.schema_version
        }

        pub fn parameters(&self) -> &Value {
            &self.0.parameters
        }
    }

    impl ApprovedRequest {
        pub fn consume(
            self,
            current: &ApprovalContext,
            registry: &ManagedToolRegistry,
            policy: &PolicySnapshot,
            surface_available: bool,
            now: Instant,
        ) -> Result<ValidatedRequest, ApprovalError> {
            if !self.0.matches_live(current, registry, policy, surface_available, now) {
                return Err(ApprovalError::Invalidated);
            }
            Ok(ValidatedRequest(self.0.request))
        }
    }

    /// One pending request per Controller-owned run slot. The caller must
    /// serialize access, bind the slot to its run and authenticate UI events.
    pub struct ApprovalSlot {
        origin: Instant,
        pending: Option<Pending>,
    }

    impl ApprovalSlot {
        pub fn new(now: Instant) -> Self {
            Self {
                origin: now,
                pending: None,
            }
        }

        #[allow(clippy::too_many_arguments)]
        pub fn propose<'a>(
            &'a mut self,
            context: ApprovalContext,
            registry: &'a ManagedToolRegistry,
            policy: &PolicySnapshot,
            tool_name: &str,
            schema_version: u32,
            parameters: Value,
            surface_available: bool,
            now: Instant,
        ) -> Result<ApprovalNotice<'a>, ApprovalError> {
            self.expire(now);
            if !surface_available {
                return Err(ApprovalError::SurfaceUnavailable);
            }
            if !context.valid() {
                return Err(ApprovalError::InvalidContext);
            }
            if self.pending.is_some() {
                return Err(ApprovalError::AlreadyPending);
            }
            let descriptor = registry
                .resolve(tool_name, schema_version)
                .map_err(|_| ApprovalError::InvalidProposal)?;
            if descriptor.target_kind() != context.target_kind {
                return Err(ApprovalError::InvalidContext);
            }
            descriptor
                .validate_parameters(&parameters)
                .map_err(|_| ApprovalError::InvalidProposal)?;
            let evaluation = policy.evaluate(registry, tool_name, schema_version);
            if evaluation.decision() != PolicyDecision::ApprovalRequired {
                return Err(ApprovalError::NotApprovalEligible);
            }
            let deadline = now
                .checked_add(APPROVAL_TTL)
                .ok_or(ApprovalError::InvalidDeadline)?;
            let expiry_offset = deadline
                .checked_duration_since(self.origin)
                .filter(|_| now >= self.origin)
                .ok_or(ApprovalError::InvalidDeadline)?;
            let parameters = canonical_value(parameters);
            let id = Uuid::new_v4();
            // Structured serialization avoids delimiter ambiguity. Expiry is
            // relative to this slot's monotonic origin, not wall-clock time.
            let binding = serde_json::json!([
                id.to_string(),
                tool_name,
                schema_version,
                &parameters,
                &context,
                evaluation.registry_revision().to_hex(),
                evaluation.policy_revision().as_bytes(),
                expiry_offset.as_nanos().to_string(),
            ]);
            let mut hash = Sha256::new();
            hash.update(b"winkterm-managed-tool-approval-v1\0");
            hash.update(serde_json::to_vec(&binding).map_err(|_| ApprovalError::InvalidProposal)?);
            let digest = ApprovalDigest(hash.finalize().into());
            let pending = self.pending.insert(Pending {
                id,
                digest,
                request: Request {
                    context,
                    tool_name: tool_name.to_owned(),
                    schema_version,
                    parameters,
                    evaluation,
                },
                deadline,
            });
            Ok(ApprovalNotice {
                id,
                digest,
                context: &pending.request.context,
                tool_name: &pending.request.tool_name,
                schema_version,
                parameters: &pending.request.parameters,
                description: descriptor.description(),
                risk: descriptor.risk_class(),
                expires_in: APPROVAL_TTL,
            })
        }

        /// The caller authenticates the interactive decision; neither the
        /// opaque ID nor the digest is a bearer credential.
        #[allow(clippy::too_many_arguments)]
        pub fn decide(
            &mut self,
            id: Uuid,
            digest: ApprovalDigest,
            current: &ApprovalContext,
            registry: &ManagedToolRegistry,
            policy: &PolicySnapshot,
            approved: bool,
            surface_available: bool,
            now: Instant,
        ) -> Result<Option<ApprovedRequest>, ApprovalError> {
            self.expire(now);
            let pending = self.pending.as_ref().ok_or(ApprovalError::NoPending)?;
            if pending.id != id {
                return Err(ApprovalError::Mismatch);
            }
            // A response for this slot is terminal even on digest mismatch,
            // stale context, policy changes or human denial.
            let pending = self.pending.take().ok_or(ApprovalError::NoPending)?;
            if pending.digest != digest {
                return Err(ApprovalError::Mismatch);
            }
            if !pending.matches_live(current, registry, policy, surface_available, now) {
                return Err(ApprovalError::Invalidated);
            }
            Ok(approved.then_some(ApprovedRequest(pending)))
        }

        pub fn expire(&mut self, now: Instant) {
            if self.pending.as_ref().is_some_and(|pending| now >= pending.deadline) {
                self.pending = None;
            }
        }

        pub fn cancel(&mut self) {
            self.pending = None;
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::managed_tool_registry::policy::PolicyMode;
        use serde_json::json;

        fn registry(risk: ToolRiskClass) -> ManagedToolRegistry {
            let schema = PayloadSchema::new(
                ValueSchema::Object {
                    fields: [("path".to_owned(), FieldSchema::required(ValueSchema::String {
                        min_bytes: 1,
                        max_bytes: 64,
                        allowed_values: None,
                    }))].into(),
                },
                128,
                1,
            ).unwrap();
            ManagedToolRegistry::from_builtins([ToolDescriptor::new(
                "fixture.write",
                1,
                "Fixture write",
                risk,
                ToolTargetKind::Workspace,
                BTreeSet::new(),
                "tools.fixture.write",
                "fixture.write",
                schema.clone(),
                schema,
            ).unwrap()]).unwrap()
        }

        fn policy(generation: u64, mode: PolicyMode) -> PolicySnapshot {
            PolicySnapshot::new("tools.fixture.write", Some(mode), None, None, false, generation).unwrap()
        }

        fn context() -> ApprovalContext {
            ApprovalContext {
                principal: "owner".into(),
                credential_generation: "generation-1".into(),
                agent_id: "agent-1".into(),
                worker_id: "worker-1".into(),
                run_id: "run-1".into(),
                task_id: "task-1".into(),
                request_id: "request-1".into(),
                workspace_id: "workspace-1".into(),
                target_kind: ToolTargetKind::Workspace,
                target_id: Some("workspace-1".into()),
                target_instance: Some("instance-1".into()),
                approval_surface_id: "surface-1".into(),
            }
        }

        fn propose(
            slot: &mut ApprovalSlot,
            registry: &ManagedToolRegistry,
            policy: &PolicySnapshot,
            now: Instant,
        ) -> (Uuid, ApprovalDigest) {
            let notice = slot.propose(
                context(), registry, policy, "fixture.write", 1,
                json!({"path":"a.txt"}), true, now,
            ).unwrap();
            assert_eq!(notice.parameters, &json!({"path":"a.txt"}));
            (notice.id, notice.digest)
        }

        #[test]
        fn single_use_and_exact_retained_parameters() {
            let now = Instant::now();
            let registry = registry(ToolRiskClass::Mutating);
            let policy = policy(1, PolicyMode::Ask);
            let mut slot = ApprovalSlot::new(now);
            let (id, digest) = propose(&mut slot, &registry, &policy, now);
            assert!(slot.propose(context(), &registry, &policy, "fixture.write", 1,
                json!({"path":"b.txt"}), true, now).is_err());
            let approved = slot.decide(id, digest, &context(), &registry, &policy, true, true, now)
                .unwrap().unwrap();
            assert!(slot.decide(id, digest, &context(), &registry, &policy, true, true, now).is_err());
            let request = approved.consume(&context(), &registry, &policy, true, now).unwrap();
            assert_eq!(request.parameters(), &json!({"path":"a.txt"}));
            assert_eq!(request.tool_name(), "fixture.write");
        }

        #[test]
        fn wrong_context_digest_and_surface_cannot_approve() {
            let now = Instant::now();
            let registry = registry(ToolRiskClass::Mutating);
            let policy = policy(1, PolicyMode::Ask);
            let mut slot = ApprovalSlot::new(now);
            let mut changed = context();
            changed.task_id = "task-2".into();
            let (id, digest) = propose(&mut slot, &registry, &policy, now);
            assert!(slot.decide(id, digest, &changed, &registry, &policy, true, true, now).is_err());
            let (id, digest) = propose(&mut slot, &registry, &policy, now);
            let mut altered = digest;
            altered.0[0] ^= 1;
            assert!(slot.decide(id, altered, &context(), &registry, &policy, true, true, now).is_err());
            assert!(slot.decide(id, digest, &context(), &registry, &policy, true, true, now).is_err());
            let (id, digest) = propose(&mut slot, &registry, &policy, now);
            assert!(slot.decide(id, digest, &context(), &registry, &policy, true, false, now).is_err());
        }

        #[test]
        fn rejects_denied_read_only_invalid_and_unavailable_proposals() {
            let now = Instant::now();
            let mut slot = ApprovalSlot::new(now);
            let reg = registry(ToolRiskClass::Mutating);
            let ask = policy(1, PolicyMode::Ask);
            for mode in [PolicyMode::Deny, PolicyMode::ReadOnly] {
                assert!(slot.propose(context(), &reg, &policy(1, mode), "fixture.write", 1,
                    json!({"path":"a"}), true, now).is_err());
            }
            assert!(slot.propose(context(), &registry(ToolRiskClass::ReadOnly), &ask,
                "fixture.write", 1, json!({"path":"a"}), true, now).is_err());
            assert!(slot.propose(context(), &reg, &ask, "fixture.write", 1,
                json!({"path":"a","approved":true}), true, now).is_err());
            assert!(slot.propose(context(), &reg, &ask, "fixture.write", 1,
                json!({"path":"a"}), false, now).is_err());
        }

        #[test]
        fn expiry_denial_and_cancellation_are_terminal() {
            let now = Instant::now();
            let registry = registry(ToolRiskClass::Mutating);
            let policy = policy(1, PolicyMode::Ask);
            let mut slot = ApprovalSlot::new(now);
            let (id, digest) = propose(&mut slot, &registry, &policy, now);
            assert!(slot.decide(id, digest, &context(), &registry, &policy, true, true,
                now + APPROVAL_TTL).is_err());
            let (id, digest) = propose(&mut slot, &registry, &policy, now);
            assert!(slot.decide(id, digest, &context(), &registry, &policy, false, true, now)
                .unwrap().is_none());
            let (id, digest) = propose(&mut slot, &registry, &policy, now);
            slot.cancel();
            assert!(slot.decide(id, digest, &context(), &registry, &policy, true, true, now).is_err());
        }

        #[test]
        fn live_recheck_rejects_policy_generation_target_and_expiry_changes() {
            let now = Instant::now();
            let registry = registry(ToolRiskClass::Mutating);
            let ask = policy(1, PolicyMode::Ask);
            let changed = policy(2, PolicyMode::Ask);
            let mut slot = ApprovalSlot::new(now);
            let (id, digest) = propose(&mut slot, &registry, &ask, now);
            assert!(slot.decide(id, digest, &context(), &registry, &changed, true, true, now).is_err());
            for case in 0..4 {
                let (id, digest) = propose(&mut slot, &registry, &ask, now);
                let approved = slot.decide(id, digest, &context(), &registry, &ask, true, true, now)
                    .unwrap().unwrap();
                let mut current = context();
                if case == 1 {
                    current.target_instance = Some("instance-2".into());
                }
                if case == 2 {
                    current.credential_generation = "generation-2".into();
                }
                assert!(approved.consume(&current, &registry,
                    if case == 0 { &changed } else { &ask }, true,
                    if case == 3 { now + APPROVAL_TTL } else { now }).is_err());
            }
        }

        #[test]
        fn canonical_objects_preserve_values_and_array_order() {
            let a = json!({"z":[2,1],"a":{"b":true,"a":null}});
            let b = json!({"a":{"a":null,"b":true},"z":[2,1]});
            assert_eq!(serde_json::to_vec(&canonical_value(a)).unwrap(),
                serde_json::to_vec(&canonical_value(b)).unwrap());
            assert_ne!(canonical_value(json!([1,2])), canonical_value(json!([2,1])));
        }
    }
}
