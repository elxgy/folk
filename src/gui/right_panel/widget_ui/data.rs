use crate::gui::theme::*;
use eframe::egui::Color32;
use folk::json::Value;

#[derive(Clone, Copy)]
pub(super) struct Data<'a> {
    pub(super) root: &'a Value,
    pub(super) item: Option<&'a Value>,
}

impl<'a> Data<'a> {
    pub(super) fn lookup(self, path: &str) -> Option<&'a Value> {
        let mut parts = path.trim().split('.');
        let mut value = match parts.next()? {
            "item" => self.item?,
            key => self.root.get(key)?,
        };
        for part in parts {
            value = match value {
                Value::Arr(items) => items.get(part.parse::<usize>().ok()?)?,
                value => value.get(part)?,
            };
        }
        Some(value)
    }

    pub(super) fn resolve(self, value: &'a Value) -> Option<&'a Value> {
        if let Some(binding) = value
            .as_str()
            .and_then(|text| text.trim().strip_prefix("{{")?.strip_suffix("}}"))
            .filter(|key| !key.contains('{') && !key.contains('}'))
        {
            self.lookup(binding)
        } else {
            Some(value)
        }
    }

    pub(super) fn number(self, field: Option<&'a Value>) -> Option<f32> {
        match self.resolve(field?)? {
            Value::Num(number) if (*number as f32).is_finite() => Some(*number as f32),
            Value::Str(s) => s.trim().parse::<f32>().ok().filter(|v| v.is_finite()),
            _ => None,
        }
    }

    pub(super) fn interpolate(self, text: &str) -> (String, bool) {
        let mut remaining = text;
        let mut resolved = String::new();
        let mut complete = true;
        while let Some((prefix, binding)) = remaining.split_once("{{") {
            let Some((key, suffix)) = binding.split_once("}}") else {
                break;
            };
            resolved.push_str(prefix);
            match self.lookup(key) {
                Some(Value::Str(value)) => resolved.push_str(value),
                Some(value @ (Value::Num(_) | Value::Bool(_))) => {
                    resolved.push_str(&value.to_json())
                }
                _ => {
                    resolved.push('—');
                    complete = false;
                }
            }
            if resolved.len() > 28 * 1024 {
                return (truncate(&resolved, 4000), false);
            }
            remaining = suffix;
        }
        resolved.push_str(remaining);
        (resolved, complete)
    }

    pub(super) fn display(self, text: &str) -> String {
        self.interpolate(text).0
    }

    pub(super) fn display_value(self, field: Option<&'a Value>) -> String {
        match field {
            Some(Value::Str(text)) => self.display(text),
            Some(value @ (Value::Num(_) | Value::Bool(_))) => value.to_json(),
            _ => "—".to_string(),
        }
    }

    pub(super) fn string_field(self, node: &'a Value, key: &str) -> Option<String> {
        let raw = node.get_str(key)?;
        let (out, ok) = self.interpolate(raw);
        let trimmed = out.trim();
        if trimmed.is_empty() || (!ok && trimmed == "—") {
            None
        } else {
            Some(trimmed.to_string())
        }
    }

    pub(super) fn tone_color(self, node: &'a Value, key: &str, default: Color32) -> Color32 {
        let name = self.string_field(node, key);
        resolve_tone(name.as_deref(), default)
    }

    pub(super) fn threshold_tone(
        self,
        node: &'a Value,
        ratio: Option<f32>,
        default: Color32,
    ) -> Color32 {
        if let Some(r) = ratio {
            let pct = (r * 100.0).clamp(0.0, 100.0);
            if let Some(danger) = self.number(node.get("danger_at")) {
                if pct >= danger {
                    return theme().red;
                }
            }
            if let Some(warn) = self.number(node.get("warn_at")) {
                if pct >= warn {
                    return theme().warn;
                }
            }
        }
        self.tone_color(node, "tone", default)
    }
}

pub(super) fn resolve_tone(name: Option<&str>, default: Color32) -> Color32 {
    match name.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("default" | "ink") => theme().ink,
        Some("soft") => theme().soft,
        Some("muted" | "neutral") => theme().muted,
        Some("faint") => theme().faint,
        Some("accent" | "link") => theme().link,
        Some("ok" | "good" | "green") => theme().ok,
        Some("warn" | "warning" | "amber") => theme().warn,
        Some("danger" | "error" | "red") => theme().red,
        _ => default,
    }
}

pub(super) fn fmt_compact_num(v: f32) -> String {
    if !v.is_finite() {
        return "—".to_string();
    }
    if (v - v.round()).abs() < 0.05 {
        format!("{:.0}", v.round())
    } else if v.abs() >= 100.0 {
        format!("{v:.0}")
    } else {
        format!("{v:.1}")
    }
}
