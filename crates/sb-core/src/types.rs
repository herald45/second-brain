//! Declarative item types: what a brain tracks beyond the built-in ones.
//!
//! Built-in items (tasks, deadlines, knowledge, ideas, resources, decisions…) have
//! dedicated behaviour. Everything else is declared in `config.toml`:
//!
//! ```toml
//! [[types]]
//! name = "recipe"                          # identifier the model uses
//! describe = "A dish to cook or that was cooked."
//! prefix = "Recipe:"                       # optional: `Recipe: Carbonara | time: 30`
//! fields = [
//!   { name = "ingredients", type = "list" },
//!   { name = "time", type = "number", describe = "minutes" },
//!   { name = "status", type = "choice", choices = ["to try", "cooked"] },
//! ]
//! ```
//!
//! The model fills these items from free text; Rust validates every field against
//! the declaration before anything is stored.

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Names the model already uses for built-in items.
const RESERVED: &[&str] = &[
    "task",
    "deadline",
    "knowledge",
    "idea",
    "resource",
    "profile",
    "event",
    "decision",
    "goal",
    "project",
    "link",
    "item",
    "concept",
    "area",
    "theme",
    "journal",
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TypeDef {
    /// Identifier, lowercase letters, digits and `_` (e.g. "recipe", "book").
    pub name: String,
    /// Display name, singular (default: the name, capitalised).
    #[serde(default)]
    pub label: Option<String>,
    /// Display name, plural; also the folder of the notes (default: label + "s").
    #[serde(default)]
    pub plural: Option<String>,
    /// What counts as one of these, for the model.
    #[serde(default)]
    pub describe: String,
    /// Optional explicit syntax, parsed without any model call.
    #[serde(default)]
    pub prefix: Option<String>,
    #[serde(default)]
    pub fields: Vec<FieldDef>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FieldDef {
    pub name: String,
    #[serde(rename = "type", default)]
    pub kind: FieldKind,
    /// Hint for the model (unit, meaning).
    #[serde(default)]
    pub describe: String,
    /// Allowed values for `choice`.
    #[serde(default)]
    pub choices: Vec<String>,
    /// Bounds for `number`.
    #[serde(default)]
    pub min: Option<f64>,
    #[serde(default)]
    pub max: Option<f64>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum FieldKind {
    #[default]
    Text,
    Number,
    Date,
    Url,
    List,
    Choice,
    Bool,
}

impl FieldKind {
    pub fn name(self) -> &'static str {
        match self {
            FieldKind::Text => "text",
            FieldKind::Number => "number",
            FieldKind::Date => "date",
            FieldKind::Url => "url",
            FieldKind::List => "list",
            FieldKind::Choice => "choice",
            FieldKind::Bool => "bool",
        }
    }
}

fn is_ident(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 32
        && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        && s.as_bytes()[0].is_ascii_lowercase()
}

fn capitalise(s: &str) -> String {
    let s = s.replace('_', " ");
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

impl TypeDef {
    pub fn label(&self) -> String {
        self.label.clone().filter(|l| !l.trim().is_empty()).unwrap_or_else(|| capitalise(&self.name))
    }

    pub fn plural(&self) -> String {
        self.plural.clone().filter(|p| !p.trim().is_empty()).unwrap_or_else(|| format!("{}s", self.label()))
    }

    pub fn field(&self, name: &str) -> Option<&FieldDef> {
        self.fields.iter().find(|f| f.name == name)
    }

    /// Validate and normalise the model's (or the user's) field values. Unknown fields
    /// and empty values are dropped; a value of the wrong type is an error.
    pub fn check_fields(
        &self,
        raw: &Map<String, Value>,
        today: chrono::NaiveDate,
    ) -> Result<Map<String, Value>, String> {
        let mut out = Map::new();
        for (key, value) in raw {
            let Some(def) = self.field(key) else { continue };
            if value.is_null() || value.as_str().is_some_and(|s| s.trim().is_empty()) {
                continue;
            }
            let clean = def.check(value, today).map_err(|e| format!("{}.{key}: {e}", self.name))?;
            out.insert(key.clone(), clean);
        }
        Ok(out)
    }

    /// One line per type for the extraction prompt.
    pub fn prompt_line(&self) -> String {
        let fields = self
            .fields
            .iter()
            .map(|f| {
                let mut s = format!("{} ({}", f.name, f.kind.name());
                if f.kind == FieldKind::Choice && !f.choices.is_empty() {
                    s.push_str(&format!(": {}", f.choices.join(" | ")));
                }
                if !f.describe.is_empty() {
                    s.push_str(&format!(", {}", f.describe));
                }
                s.push(')');
                s
            })
            .collect::<Vec<_>>()
            .join(", ");
        let describe = if self.describe.is_empty() { self.label() } else { self.describe.clone() };
        if fields.is_empty() {
            format!("\"{}\": {describe}", self.name)
        } else {
            format!("\"{}\": {describe} Fields: {fields}.", self.name)
        }
    }
}

impl FieldDef {
    fn check(&self, v: &Value, today: chrono::NaiveDate) -> Result<Value, String> {
        let text = |v: &Value| -> Result<String, String> {
            match v {
                Value::String(s) => Ok(s.split_whitespace().collect::<Vec<_>>().join(" ")),
                Value::Number(n) => Ok(n.to_string()),
                Value::Bool(b) => Ok(b.to_string()),
                _ => Err("expected text".into()),
            }
        };
        Ok(match self.kind {
            FieldKind::Text => Value::String(crate::util::truncate_chars(&text(v)?, 600)),
            FieldKind::Number => {
                let n = match v {
                    Value::Number(n) => n.as_f64(),
                    Value::String(s) => s.trim().trim_end_matches(['m', 'h', '€', '$', '%']).trim().parse().ok(),
                    _ => None,
                }
                .ok_or("expected a number")?;
                if self.min.is_some_and(|m| n < m) || self.max.is_some_and(|m| n > m) {
                    return Err(format!("{n} out of range"));
                }
                serde_json::Number::from_f64(n).map(Value::Number).ok_or("expected a number")?
            }
            FieldKind::Date => {
                let s = text(v)?;
                let d = crate::util::parse_date(&s)
                    .or_else(|| crate::dates::find_dates(&s, today).into_iter().next().map(|m| m.date))
                    .ok_or_else(|| format!("bad date '{s}'"))?;
                Value::String(d.to_string())
            }
            FieldKind::Url => {
                let s = text(v)?;
                if !(s.starts_with("http://") || s.starts_with("https://")) || s.contains(' ') {
                    return Err(format!("bad url '{s}'"));
                }
                Value::String(crate::util::truncate_chars(&s, 300))
            }
            FieldKind::List => {
                let items: Vec<String> = match v {
                    Value::Array(a) => a.iter().filter_map(|x| text(x).ok()).collect(),
                    other => text(other)?.split([',', ';']).map(|s| s.trim().to_string()).collect(),
                };
                let items: Vec<Value> = items
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .take(40)
                    .map(|s| Value::String(crate::util::truncate_chars(&s, 120)))
                    .collect();
                if items.is_empty() {
                    return Err("empty list".into());
                }
                Value::Array(items)
            }
            FieldKind::Choice => {
                let s = text(v)?;
                let found = self.choices.iter().find(|c| c.eq_ignore_ascii_case(s.trim()));
                Value::String(found.ok_or_else(|| format!("'{s}' is not one of {}", self.choices.join(", ")))?.clone())
            }
            FieldKind::Bool => match v {
                Value::Bool(b) => Value::Bool(*b),
                other => match text(other)?.to_lowercase().as_str() {
                    "true" | "yes" | "oui" | "1" => Value::Bool(true),
                    "false" | "no" | "non" | "0" => Value::Bool(false),
                    s => return Err(format!("expected yes/no, got '{s}'")),
                },
            },
        })
    }
}

/// Render a field value for humans ("eggs, pecorino", "30", "2026-12-08").
pub fn show(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(a) => a.iter().map(show).collect::<Vec<_>>().join(", "),
        Value::Number(n) => match n.as_f64() {
            Some(f) if f.fract() == 0.0 && f.abs() < 1e15 => format!("{}", f as i64),
            _ => n.to_string(),
        },
        Value::Bool(true) => "yes".into(),
        Value::Bool(false) => "no".into(),
        other => other.to_string(),
    }
}

/// Explicit syntax for a declared type, parsed without any model call:
/// `Recipe: Carbonara | time: 25 | ingredients: eggs, pecorino`. The first part is the
/// title; `field: value` parts fill declared fields (by name or with spaces for `_`).
/// Returns (type name, title, raw fields) for a one-line block that starts with a prefix.
pub fn explicit(text: &str, types: &[TypeDef]) -> Option<(String, String, Map<String, Value>)> {
    let line = crate::journal::strip_marker(text).trim();
    if line.contains('\n') {
        return None;
    }
    let lower = line.to_lowercase();
    for def in types {
        let Some(prefix) = def.prefix.as_deref().map(str::trim) else { continue };
        if !lower.starts_with(&prefix.to_lowercase()) {
            continue;
        }
        let mut parts = line[prefix.len()..].split(" | ");
        let title = parts.next().unwrap_or("").trim().to_string();
        if title.is_empty() {
            return None;
        }
        let mut fields = Map::new();
        for part in parts {
            let Some((key, value)) = part.split_once(':') else { continue };
            let key = key.trim().to_lowercase().replace(' ', "_");
            if def.field(&key).is_some() {
                fields.insert(key, Value::String(value.trim().to_string()));
            }
        }
        return Some((def.name.clone(), title, fields));
    }
    None
}

/// Check the declarations themselves when the config is loaded.
pub fn check_schema(types: &[TypeDef]) -> Result<()> {
    let mut seen = std::collections::HashSet::new();
    for t in types {
        if !is_ident(&t.name) {
            bail!("[[types]] name '{}' must be lowercase letters, digits or _", t.name);
        }
        if RESERVED.contains(&t.name.as_str()) {
            bail!("[[types]] name '{}' is a built-in item type", t.name);
        }
        if !seen.insert(t.name.clone()) {
            bail!("[[types]] '{}' is declared twice", t.name);
        }
        let mut fields = std::collections::HashSet::new();
        for f in &t.fields {
            if !is_ident(&f.name) {
                bail!("field '{}' of type '{}' must be lowercase letters, digits or _", f.name, t.name);
            }
            if !fields.insert(&f.name) {
                bail!("field '{}' of type '{}' is declared twice", f.name, t.name);
            }
            if f.kind == FieldKind::Choice && f.choices.is_empty() {
                bail!("choice field '{}' of type '{}' needs `choices`", f.name, t.name);
            }
        }
        if let Some(p) = &t.prefix
            && (p.trim().is_empty() || !p.trim_end().ends_with(':'))
        {
            bail!("prefix of type '{}' must end with ':' (e.g. \"Recipe:\")", t.name);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn recipe() -> TypeDef {
        toml::from_str(
            r#"
            name = "recipe"
            describe = "A dish to cook."
            prefix = "Recipe:"
            fields = [
              { name = "ingredients", type = "list" },
              { name = "time", type = "number", describe = "minutes", min = 0 },
              { name = "status", type = "choice", choices = ["to try", "cooked"] },
              { name = "source", type = "url" },
              { name = "cooked_on", type = "date" },
              { name = "vegetarian", type = "bool" },
              { name = "notes" },
            ]"#,
        )
        .unwrap()
    }

    fn today() -> chrono::NaiveDate {
        chrono::NaiveDate::from_ymd_opt(2026, 12, 8).unwrap()
    }

    #[test]
    fn labels_default_from_the_name() {
        let t = recipe();
        assert_eq!(t.label(), "Recipe");
        assert_eq!(t.plural(), "Recipes");
        assert_eq!(t.fields[6].kind, FieldKind::Text);
    }

    #[test]
    fn fields_are_validated_and_normalised() {
        let t = recipe();
        let raw = json!({"ingredients":"eggs, pecorino ; guanciale","time":"30m","status":"Cooked",
            "source":"https://example.org/c","cooked_on":"2026-12-07","vegetarian":"no","notes":"  very   good ",
            "unknown":"dropped","empty":""});
        let out = t.check_fields(raw.as_object().unwrap(), today()).unwrap();
        assert_eq!(
            Value::Object(out),
            json!({"ingredients":["eggs","pecorino","guanciale"],"time":30.0,"status":"cooked",
                "source":"https://example.org/c","cooked_on":"2026-12-07","vegetarian":false,"notes":"very good"})
        );
        for bad in
            [json!({"time":"soon"}), json!({"time":-5}), json!({"status":"maybe"}), json!({"source":"not a url"})]
        {
            assert!(t.check_fields(bad.as_object().unwrap(), today()).is_err(), "accepted {bad}");
        }
    }

    #[test]
    fn schema_errors_are_explained() {
        let ok = recipe();
        assert!(check_schema(std::slice::from_ref(&ok)).is_ok());
        let mut dup = vec![ok.clone(), ok.clone()];
        assert!(check_schema(&dup).unwrap_err().to_string().contains("twice"));
        dup[1].name = "task".into();
        assert!(check_schema(&dup).unwrap_err().to_string().contains("built-in"));
        let mut bad = ok.clone();
        bad.name = "Book Club".into();
        assert!(check_schema(&[bad]).is_err());
        let mut no_choices = ok.clone();
        no_choices.fields[2].choices.clear();
        assert!(check_schema(&[no_choices]).unwrap_err().to_string().contains("choices"));
        let mut prefix = ok;
        prefix.prefix = Some("Recipe".into());
        assert!(check_schema(&[prefix]).is_err());
    }

    #[test]
    fn prompt_line_lists_fields() {
        let line = recipe().prompt_line();
        assert!(line.starts_with("\"recipe\": A dish to cook. Fields: ingredients (list), time (number, minutes)"));
        assert!(line.contains("status (choice: to try | cooked)"));
    }

    #[test]
    fn prefix_lines_are_parsed_without_a_model() {
        let types = [recipe()];
        let (kind, title, fields) =
            explicit("- recipe: Carbonara | time: 25 | Ingredients: eggs, pecorino | color: red", &types).unwrap();
        assert_eq!((kind.as_str(), title.as_str()), ("recipe", "Carbonara"));
        assert_eq!(Value::Object(fields), json!({"time":"25","ingredients":"eggs, pecorino"}));
        assert!(explicit("Recipe:", &types).is_none());
        assert!(explicit("Recipes are fun", &types).is_none());
        assert!(explicit("Recipe: A\nmore text", &types).is_none());
    }

    #[test]
    fn values_are_shown_plainly() {
        assert_eq!(show(&json!(["a", "b"])), "a, b");
        assert_eq!(show(&json!(30.0)), "30");
        assert_eq!(show(&json!(2.5)), "2.5");
        assert_eq!(show(&json!(true)), "yes");
    }
}
