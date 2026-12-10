//! The JSON Schemas of tool arguments (docs/features/system-tools/
//! tools-and-results.md, arguments and schemas).
//!
//! Each tool's arguments are a Rust type, and its schema is generated from the
//! type, so the schema and the parser cannot disagree. The schemas sent to
//! models are self-contained and work in strict mode: every property is
//! required, optional ones accept `null`, no other properties are allowed, and
//! keywords that strict mode refuses are left out. The field documentation of
//! an argument type is what the model reads about each property.

use std::collections::HashSet;

use schemars::JsonSchema;
use schemars::generate::SchemaSettings;
use serde_json::{Map, Value};

/// Keywords that strict mode refuses or that only add noise. Limits that they
/// would state are in the property descriptions instead.
const REMOVED_KEYWORDS: [&str; 14] = [
    "$schema",
    "title",
    "format",
    "pattern",
    "default",
    "examples",
    "minimum",
    "maximum",
    "exclusiveMinimum",
    "exclusiveMaximum",
    "minLength",
    "maxLength",
    "minItems",
    "maxItems",
];

/// Keywords rejected or ignored in OpenAI strict tool schemas.
const FORBIDDEN_STRICT_KEYWORDS: [&str; 38] = [
    "$schema",
    "$ref",
    "$defs",
    "definitions",
    "$id",
    "$anchor",
    "const",
    "oneOf",
    "allOf",
    "not",
    "if",
    "then",
    "else",
    "dependentRequired",
    "dependentSchemas",
    "nullable",
    "title",
    "format",
    "pattern",
    "default",
    "examples",
    "minimum",
    "maximum",
    "exclusiveMinimum",
    "exclusiveMaximum",
    "multipleOf",
    "minLength",
    "maxLength",
    "minItems",
    "maxItems",
    "uniqueItems",
    "prefixItems",
    "contains",
    "minProperties",
    "maxProperties",
    "patternProperties",
    "propertyNames",
    "unevaluatedProperties",
];

/// JSON Schema primitive and composite type names allowed in strict tool schemas.
const VALID_SCHEMA_TYPES: [&str; 7] = [
    "string", "number", "integer", "boolean", "array", "object", "null",
];

/// Scalar type names that may carry an `enum` in strict tool schemas.
const ENUM_SCALAR_TYPES: [&str; 4] = ["string", "number", "integer", "boolean"];

/// Validates that `schema` follows the strict JSON Schema subset that strict
/// providers such as OpenAI enforce for `strict: true` function tools.
///
/// Returns one problem description for each violation, and an empty vector when
/// the schema is valid.
pub fn check_strict_schema(schema: &Value) -> Vec<String> {
    let mut problems = Vec::new();
    check_strict_node(schema, "$", true, &mut problems);
    problems
}

fn check_strict_node(node: &Value, path: &str, is_root: bool, problems: &mut Vec<String>) {
    let Some(map) = node.as_object() else {
        problems.push(format!("{path}: schema must be a JSON object"));
        return;
    };

    for keyword in FORBIDDEN_STRICT_KEYWORDS {
        if map.contains_key(keyword) {
            problems.push(format!(
                "{path}: keyword {keyword:?} is not allowed in strict tool schemas"
            ));
        }
    }

    if let Some(branches) = map.get("anyOf") {
        check_strict_any_of(map, branches, path, is_root, problems);
        return;
    }

    let Some(types) = check_strict_types(map.get("type"), path, is_root, problems) else {
        return;
    };

    if types.contains(&"object") || map.contains_key("properties") {
        check_strict_object(map, path, problems);
    }

    if types.contains(&"array") || map.contains_key("items") {
        match map.get("items") {
            Some(items) => check_strict_node(items, &format!("{path}.items"), false, problems),
            None => problems.push(format!("{path}: array schema must define \"items\"")),
        }
    }

    if let Some(enum_values) = map.get("enum") {
        check_strict_enum(map.get("type"), enum_values, path, problems);
    }
}

fn check_strict_any_of(
    map: &Map<String, Value>,
    branches: &Value,
    path: &str,
    is_root: bool,
    problems: &mut Vec<String>,
) {
    if is_root {
        problems.push(format!("{path}: root schema must be an object, not anyOf"));
    }

    let conflicting = ["type", "properties", "items", "enum"]
        .into_iter()
        .any(|key| map.contains_key(key));

    if conflicting {
        problems.push(format!(
            "{path}: anyOf must not be combined with type, properties, items, or enum"
        ));
    }

    let Some(items) = branches.as_array() else {
        problems.push(format!("{path}: anyOf must be an array"));
        return;
    };

    if items.is_empty() {
        problems.push(format!("{path}: anyOf must not be empty"));
        return;
    }

    for (index, branch) in items.iter().enumerate() {
        check_strict_node(branch, &format!("{path}.anyOf[{index}]"), false, problems);
    }
}

fn check_strict_types<'a>(
    type_value: Option<&'a Value>,
    path: &str,
    is_root: bool,
    problems: &mut Vec<String>,
) -> Option<Vec<&'a str>> {
    let Some(value) = type_value else {
        problems.push(format!("{path}: schema must declare \"type\" or \"anyOf\""));
        return None;
    };

    if is_root {
        if value.as_str() != Some("object") {
            problems.push(format!(
                "{path}: root schema must have \"type\": \"object\""
            ));
            return None;
        }
        return Some(vec!["object"]);
    }

    match value {
        Value::String(name) => {
            if !VALID_SCHEMA_TYPES.contains(&name.as_str()) {
                problems.push(format!("{path}: unknown schema type {name:?}"));
                return None;
            }

            Some(vec![name.as_str()])
        }
        Value::Array(items) => {
            if items.is_empty() {
                problems.push(format!("{path}: \"type\" array must not be empty"));
                return None;
            }

            let mut seen = HashSet::new();
            let mut parsed = Vec::with_capacity(items.len());

            for item in items {
                let Some(name) = item.as_str() else {
                    problems.push(format!("{path}: \"type\" array entries must be strings"));
                    continue;
                };

                if !VALID_SCHEMA_TYPES.contains(&name) {
                    problems.push(format!("{path}: unknown schema type {name:?}"));
                    continue;
                }

                if !seen.insert(name) {
                    problems.push(format!("{path}: duplicate type {name:?} in \"type\" array"));
                    continue;
                }

                parsed.push(name);
            }

            Some(parsed)
        }
        _other => {
            problems.push(format!(
                "{path}: \"type\" must be a string or array of strings"
            ));
            None
        }
    }
}

fn check_strict_object(map: &Map<String, Value>, path: &str, problems: &mut Vec<String>) {
    if map.get("additionalProperties") != Some(&Value::Bool(false)) {
        problems.push(format!(
            "{path}: object schema must set \"additionalProperties\": false"
        ));
    }

    let Some(properties) = map.get("properties").and_then(Value::as_object) else {
        problems.push(format!("{path}: object schema must define \"properties\""));
        return;
    };

    for (name, subschema) in properties {
        check_strict_node(
            subschema,
            &format!("{path}.properties.{name}"),
            false,
            problems,
        );
    }

    let Some(required) = map.get("required").and_then(Value::as_array) else {
        problems.push(format!(
            "{path}: object schema must define \"required\" listing every property"
        ));
        return;
    };

    let mut required_names = HashSet::with_capacity(required.len());

    for entry in required {
        let Some(name) = entry.as_str() else {
            problems.push(format!("{path}: \"required\" entries must be strings"));
            continue;
        };

        if !required_names.insert(name) {
            problems.push(format!(
                "{path}: duplicate property {name:?} in \"required\""
            ));
        }

        if !properties.contains_key(name) {
            problems.push(format!(
                "{path}: \"required\" names {name:?}, which is not in \"properties\""
            ));
        }
    }

    for name in properties.keys() {
        if !required_names.contains(name.as_str()) {
            problems.push(format!(
                "{path}: property {name:?} must be listed in \"required\" (use a nullable type if optional)"
            ));
        }
    }
}

fn check_strict_enum(
    type_value: Option<&Value>,
    enum_values: &Value,
    path: &str,
    problems: &mut Vec<String>,
) {
    let Some(values) = enum_values.as_array() else {
        problems.push(format!("{path}: \"enum\" must be an array"));
        return;
    };

    if values.is_empty() {
        problems.push(format!("{path}: \"enum\" must not be empty"));
        return;
    }

    let scalar_type = type_value.and_then(Value::as_str);

    if scalar_type.is_none_or(|kind| !ENUM_SCALAR_TYPES.contains(&kind)) {
        problems.push(format!(
            "{path}: strict \"enum\" must pair with a single scalar \"type\" (use anyOf with {{\"type\": \"null\"}} for nullable enums)"
        ));
        return;
    }

    let kind = scalar_type.unwrap_or_default();

    for value in values {
        let matches_type = match kind {
            "string" => value.is_string(),
            "integer" => value.is_i64() || value.is_u64(),
            "number" => value.is_number(),
            "boolean" => value.is_boolean(),
            _other => false,
        };

        if !matches_type {
            problems.push(format!(
                "{path}: \"enum\" entry {value} does not match scalar type {kind:?}"
            ));
        }
    }
}

/// The schema of a tool's arguments.
pub(crate) fn parameters<T: JsonSchema>() -> Value {
    let mut settings = SchemaSettings::draft2020_12();
    settings.inline_subschemas = true;
    settings.meta_schema = None;
    let mut schema = settings
        .into_generator()
        .into_root_schema_for::<T>()
        .to_value();
    if let Value::Object(root) = &mut schema {
        // The tool's own description goes with the tool, not its arguments.
        root.remove("description");
        if !root.contains_key("properties") {
            root.insert("properties".to_owned(), Value::Object(Map::new()));
        }
    }
    make_strict(&mut schema);
    schema
}

/// Makes a schema and its subschemas strict.
fn make_strict(schema: &mut Value) {
    let Value::Object(map) = schema else {
        return;
    };

    for keyword in REMOVED_KEYWORDS {
        map.remove(keyword);
    }

    if let Some(Value::String(description)) = map.get_mut("description") {
        *description = unwrap_lines(description);
    }

    if let Some(value) = map.remove("const") {
        if !map.contains_key("type")
            && let Some(kind) = scalar_type_of(&value)
        {
            map.insert("type".to_owned(), Value::String(kind.to_owned()));
        }
        map.insert("enum".to_owned(), Value::Array(vec![value]));
    }

    if let Some(branches) = map.remove("oneOf") {
        map.insert("anyOf".to_owned(), branches);
    }

    normalize_nullable_enum(map);

    let names = match map.get_mut("properties") {
        Some(Value::Object(properties)) => {
            properties.values_mut().for_each(make_strict);
            Some(
                properties
                    .keys()
                    .map(|name| Value::String(name.clone()))
                    .collect::<Vec<_>>(),
            )
        }
        _ => None,
    };

    if let Some(names) = names {
        map.insert("required".to_owned(), Value::Array(names));
        map.insert("additionalProperties".to_owned(), Value::Bool(false));
    }

    if let Some(items) = map.get_mut("items") {
        make_strict(items);
    }

    for keyword in ["anyOf", "allOf"] {
        if let Some(Value::Array(subschemas)) = map.get_mut(keyword) {
            subschemas.iter_mut().for_each(make_strict);
        }
    }
}

/// Scalar JSON Schema type name matching a literal `const` value.
fn scalar_type_of(value: &Value) -> Option<&'static str> {
    match value {
        Value::String(_) => Some("string"),
        Value::Bool(_) => Some("boolean"),
        Value::Number(number) if number.is_i64() || number.is_u64() => Some("integer"),
        Value::Number(_) => Some("number"),
        _other => None,
    }
}

/// Rewrites `"type": ["T", "null"], "enum": [..., null]` into an `anyOf` with
/// a typed non-null enum branch and a `{"type": "null"}` branch.
fn normalize_nullable_enum(map: &mut Map<String, Value>) {
    let Some(Value::Array(types)) = map.get("type") else {
        return;
    };

    if !map.contains_key("enum") {
        return;
    }

    let has_null = types.iter().any(|item| item.as_str() == Some("null"));
    let non_null: Vec<String> = types
        .iter()
        .filter_map(Value::as_str)
        .filter(|kind| *kind != "null")
        .map(str::to_owned)
        .collect();

    if !has_null || non_null.len() != 1 {
        return;
    }

    let Some(Value::Array(values)) = map.remove("enum") else {
        return;
    };
    map.remove("type");

    let filtered: Vec<Value> = values
        .into_iter()
        .filter(|value| !value.is_null())
        .collect();
    let mut scalar_branch = Map::new();
    scalar_branch.insert("type".to_owned(), Value::String(non_null[0].clone()));
    scalar_branch.insert("enum".to_owned(), Value::Array(filtered));

    let mut null_branch = Map::new();
    null_branch.insert("type".to_owned(), Value::String("null".to_owned()));

    map.insert(
        "anyOf".to_owned(),
        Value::Array(vec![
            Value::Object(scalar_branch),
            Value::Object(null_branch),
        ]),
    );
}

/// A doc comment's text with the line breaks of its wrapping removed:
/// lines join with a space, and paragraphs stay apart.
fn unwrap_lines(text: &str) -> String {
    text.split("\n\n")
        .map(|paragraph| {
            paragraph
                .lines()
                .map(str::trim)
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

#[cfg(test)]
mod tests {
    use schemars::JsonSchema;
    use serde::Deserialize;
    use serde_json::json;

    use super::{check_strict_schema, parameters, unwrap_lines};

    /// Choice used to verify nullable enum normalization.
    #[derive(Deserialize, JsonSchema)]
    #[serde(rename_all = "snake_case")]
    enum Mode {
        Fast,
        Full,
    }

    /// Arguments of a made-up tool.
    #[derive(Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    #[expect(dead_code, reason = "only the schema of the type is tested")]
    struct Arguments {
        /// The pattern to match.
        pattern: String,
        /// How many to return.
        #[serde(default)]
        limit: Option<u32>,
        /// The changes.
        edits: Vec<Edit>,
    }

    /// Arguments containing a nullable enum.
    #[derive(Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    #[expect(dead_code, reason = "only the schema of the type is tested")]
    struct ModeArguments {
        /// Optional mode.
        mode: Option<Mode>,
    }

    /// One change.
    #[derive(Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    #[expect(dead_code, reason = "only the schema of the type is tested")]
    struct Edit {
        /// The text to replace.
        old_text: String,
    }

    #[test]
    fn wrapped_doc_comments_read_as_sentences() {
        assert_eq!(
            unwrap_lines("The folder. The workspace when\nnull.\n\nA second paragraph."),
            "The folder. The workspace when null.\n\nA second paragraph."
        );
    }

    #[test]
    fn schemas_are_strict_and_self_contained() {
        let schema = parameters::<Arguments>();
        assert_eq!(check_strict_schema(&schema), Vec::<String>::new());
        assert_eq!(
            schema,
            json!({
                "type": "object",
                "properties": {
                    "pattern": { "type": "string", "description": "The pattern to match." },
                    "limit": { "type": ["integer", "null"], "description": "How many to return." },
                    "edits": {
                        "type": "array",
                        "description": "The changes.",
                        "items": {
                            "type": "object",
                            "description": "One change.",
                            "properties": {
                                "old_text": { "type": "string", "description": "The text to replace." }
                            },
                            "required": ["old_text"],
                            "additionalProperties": false
                        }
                    }
                },
                "required": ["edits", "limit", "pattern"],
                "additionalProperties": false
            })
        );
    }

    #[test]
    fn nullable_enums_normalize_to_strict_any_of() {
        let schema = parameters::<ModeArguments>();
        assert_eq!(check_strict_schema(&schema), Vec::<String>::new());
        assert_eq!(
            schema["properties"]["mode"]["anyOf"],
            json!([
                { "type": "string", "enum": ["fast", "full"] },
                { "type": "null" }
            ])
        );
    }

    #[test]
    fn check_strict_schema_rejects_non_strict_constructs() {
        let missing_required = json!({
            "type": "object",
            "properties": {
                "a": { "type": "string" },
                "b": { "type": ["integer", "null"], "minimum": 1 }
            },
            "required": ["a"],
            "additionalProperties": false
        });
        let problems = check_strict_schema(&missing_required);
        assert!(
            problems
                .iter()
                .any(|p| p.contains("must be listed in \"required\"")),
            "{problems:#?}"
        );
        assert!(
            problems.iter().any(|p| p.contains("\"minimum\"")),
            "{problems:#?}"
        );

        let const_and_nullable_enum = json!({
            "type": "object",
            "properties": {
                "kind": { "const": "click" },
                "mode": { "type": ["string", "null"], "enum": ["a", "b", null] }
            },
            "required": ["kind", "mode"],
            "additionalProperties": false
        });
        let problems = check_strict_schema(&const_and_nullable_enum);
        assert!(
            problems.iter().any(|p| p.contains("\"const\"")),
            "{problems:#?}"
        );
        assert!(
            problems
                .iter()
                .any(|p| p.contains("single scalar \"type\"")),
            "{problems:#?}"
        );

        let root_any_of = json!({
            "anyOf": [
                { "type": "object", "properties": {}, "required": [], "additionalProperties": false }
            ]
        });
        let problems = check_strict_schema(&root_any_of);
        assert!(
            problems
                .iter()
                .any(|p| p.contains("root schema must be an object")),
            "{problems:#?}"
        );

        let missing_additional = json!({
            "type": "object",
            "properties": {},
            "required": []
        });
        let problems = check_strict_schema(&missing_additional);
        assert!(
            problems.iter().any(|p| p.contains("additionalProperties")),
            "{problems:#?}"
        );
    }
}
