use crate::json::Value;
use std::path::{Component, Path};

const MAX_VIEW_BYTES: usize = 96 * 1024;
const MAX_NODES: usize = 160;
const MAX_DEPTH: usize = 12;
const MAX_TEXT_CHARS: usize = 4096;
const MAX_SVG_CHARS: usize = 24 * 1024;

const TONES: &[&str] = &[
    "default", "muted", "faint", "accent", "ok", "warn", "danger",
];
const BADGE_TONES: &[&str] = &["neutral", "muted", "accent", "ok", "warn", "danger"];
const SURFACE_TONES: &[&str] = &["subtle", "raised", "accent", "ok", "warn", "danger"];
const WIDGET_ICONS: &[&str] = &[
    "cpu",
    "gpu",
    "memory",
    "disk",
    "thermometer",
    "zap",
    "activity",
    "clock",
    "sun",
    "cloud",
    "rain",
    "wind",
    "git-branch",
    "terminal",
    "folder",
    "file",
    "check",
    "alert",
    "info",
    "globe",
    "server",
    "refresh",
    "play",
    "sparkles",
    "gauge",
];

pub fn validate_widget_view(view: &Value) -> Result<(), String> {
    if !matches!(view, Value::Obj(_)) {
        return Err("view must be a JSON object".to_string());
    }
    if view.to_json().len() > MAX_VIEW_BYTES {
        return Err(format!("view exceeds {} bytes", MAX_VIEW_BYTES));
    }
    if view.get_num("version") != Some(1.0) {
        return Err("view.version must be 1".to_string());
    }
    let mut count = 0;
    validate_node(view, "$", 0, &mut count, false)
}

pub(super) fn validate_widget_file(file: &str) -> Result<(), String> {
    validate_workspace_relative_file(file, "json", "ui widget file")
}

fn validate_workspace_relative_file(file: &str, ext: &str, what: &str) -> Result<(), String> {
    let trimmed = file.trim();
    if trimmed.is_empty() {
        return Err(format!("{what} must not be empty"));
    }
    let path = Path::new(trimmed);
    if path.is_absolute()
        || path.components().any(|component| {
            matches!(
                component,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        return Err(format!("{what} must stay inside the active workspace"));
    }
    if path.extension().and_then(|e| e.to_str()) != Some(ext) {
        return Err(format!("{what} must use the .{ext} extension"));
    }
    Ok(())
}

fn validate_node(
    node: &Value,
    path: &str,
    depth: usize,
    count: &mut usize,
    in_repeat: bool,
) -> Result<(), String> {
    *count += 1;
    if *count > MAX_NODES {
        return Err(format!("{path}: layout exceeds {MAX_NODES} nodes"));
    }
    if depth > MAX_DEPTH {
        return Err(format!("{path}: layout exceeds {MAX_DEPTH} levels"));
    }
    if !matches!(node, Value::Obj(_)) {
        return Err(format!("{path}: node must be an object"));
    }
    if depth > 0 && node.get("version").is_some() {
        return Err(format!("{path}.version is only allowed on the root view"));
    }

    let kind = required_string(node, "type", path)?;
    match kind {
        "column" => {
            reject_unknown(node, path, &["version", "type", "children", "gap"])?;
            let children = validate_children(node, path)?;
            optional_number_range(node, "gap", 0.0, 48.0, path)?;
            for (idx, child) in children.iter().enumerate() {
                validate_node(
                    child,
                    &format!("{path}.children[{idx}]"),
                    depth + 1,
                    count,
                    in_repeat,
                )?;
            }
        }
        "row" => {
            reject_unknown(
                node,
                path,
                &["version", "type", "children", "gap", "align", "weights"],
            )?;
            let children = validate_children(node, path)?;
            optional_number_range(node, "gap", 0.0, 48.0, path)?;
            optional_enum(node, "align", &["start", "center", "end"], path)?;
            if let Some(weights) = node.get("weights") {
                let Some(arr) = weights.as_arr() else {
                    return Err(format!("{path}.weights must be an array of positive numbers"));
                };
                if arr.len() != children.len() {
                    return Err(format!(
                        "{path}.weights length ({}) must match children length ({})",
                        arr.len(),
                        children.len()
                    ));
                }
                if !arr
                    .iter()
                    .all(|v| matches!(v, Value::Num(n) if n.is_finite() && *n > 0.0))
                {
                    return Err(format!(
                        "{path}.weights must contain only positive numbers"
                    ));
                }
            }
            for (idx, child) in children.iter().enumerate() {
                validate_node(
                    child,
                    &format!("{path}.children[{idx}]"),
                    depth + 1,
                    count,
                    in_repeat,
                )?;
            }
        }
        "grid" => {
            reject_unknown(
                node,
                path,
                &["version", "type", "children", "columns", "gap"],
            )?;
            let children = validate_children(node, path)?;
            if node.get("columns").is_some() {
                let cols = required_number(node, "columns", path)?;
                if cols.fract() != 0.0 || !(2.0..=4.0).contains(&cols) {
                    return Err(format!("{path}.columns must be an integer from 2 to 4"));
                }
            }
            optional_number_range(node, "gap", 0.0, 48.0, path)?;
            for (idx, child) in children.iter().enumerate() {
                validate_node(
                    child,
                    &format!("{path}.children[{idx}]"),
                    depth + 1,
                    count,
                    in_repeat,
                )?;
            }
        }
        "surface" => {
            reject_unknown(
                node,
                path,
                &["version", "type", "children", "gap", "padding", "tone"],
            )?;
            let children = validate_children(node, path)?;
            optional_number_range(node, "gap", 0.0, 48.0, path)?;
            optional_number_range(node, "padding", 0.0, 24.0, path)?;
            optional_tone_or_binding(node, "tone", SURFACE_TONES, path, in_repeat)?;
            for (idx, child) in children.iter().enumerate() {
                validate_node(
                    child,
                    &format!("{path}.children[{idx}]"),
                    depth + 1,
                    count,
                    in_repeat,
                )?;
            }
        }
        "divider" => {
            reject_unknown(node, path, &["version", "type", "margin"])?;
            optional_number_range(node, "margin", 0.0, 24.0, path)?;
        }
        "spacer" => {
            reject_unknown(node, path, &["version", "type", "height"])?;
            let height = required_number(node, "height", path)?;
            if !(0.0..=240.0).contains(&height) {
                return Err(format!("{path}.height must be between 0 and 240"));
            }
        }
        "repeat" => {
            reject_unknown(node, path, &["version", "type", "items", "template", "gap"])?;
            validate_items(
                required(node, "items", path)?,
                &format!("{path}.items"),
                in_repeat,
            )?;
            optional_number_range(node, "gap", 0.0, 48.0, path)?;
            validate_node(
                required(node, "template", path)?,
                &format!("{path}.template"),
                depth + 1,
                count,
                true,
            )?;
        }
        "text" => {
            reject_unknown(
                node,
                path,
                &[
                    "version", "type", "text", "size", "tone", "mono", "align", "wrap",
                ],
            )?;
            validate_interpolation(
                required_string(node, "text", path)?,
                &format!("{path}.text"),
                in_repeat,
            )?;
            optional_enum(
                node,
                "size",
                &["caption", "body", "subtitle", "title", "display"],
                path,
            )?;
            optional_tone_or_binding(node, "tone", TONES, path, in_repeat)?;
            optional_bool(node, "mono", path)?;
            optional_enum(node, "align", &["left", "center", "right"], path)?;
            optional_bool(node, "wrap", path)?;
        }
        "metric" => {
            reject_unknown(
                node,
                path,
                &[
                    "version",
                    "type",
                    "label",
                    "value",
                    "unit",
                    "sublabel",
                    "delta",
                    "tone",
                    "delta_tone",
                    "size",
                    "align",
                ],
            )?;
            validate_interpolation(
                required_string(node, "label", path)?,
                &format!("{path}.label"),
                in_repeat,
            )?;
            validate_display_value(required(node, "value", path)?, &format!("{path}.value"), in_repeat)?;
            optional_interpolated_string(node, "unit", path, in_repeat)?;
            optional_interpolated_string(node, "sublabel", path, in_repeat)?;
            optional_interpolated_string(node, "delta", path, in_repeat)?;
            optional_tone_or_binding(node, "tone", TONES, path, in_repeat)?;
            optional_tone_or_binding(node, "delta_tone", TONES, path, in_repeat)?;
            optional_enum(node, "size", &["compact", "default", "large"], path)?;
            optional_enum(node, "align", &["left", "center"], path)?;
        }
        "kv" => {
            reject_unknown(
                node,
                path,
                &["version", "type", "label", "value", "tone", "dot", "mono"],
            )?;
            validate_interpolation(
                required_string(node, "label", path)?,
                &format!("{path}.label"),
                in_repeat,
            )?;
            validate_display_value(required(node, "value", path)?, &format!("{path}.value"), in_repeat)?;
            optional_tone_or_binding(node, "tone", TONES, path, in_repeat)?;
            optional_tone_or_binding(node, "dot", TONES, path, in_repeat)?;
            optional_bool(node, "mono", path)?;
        }
        "badge" => {
            reject_unknown(node, path, &["version", "type", "text", "tone", "dot"])?;
            validate_interpolation(
                required_string(node, "text", path)?,
                &format!("{path}.text"),
                in_repeat,
            )?;
            optional_tone_or_binding(node, "tone", BADGE_TONES, path, in_repeat)?;
            optional_bool(node, "dot", path)?;
        }
        "icon" => {
            reject_unknown(node, path, &["version", "type", "name", "size", "tone"])?;
            let name = required_string(node, "name", path)?;
            validate_icon_name(name, &format!("{path}.name"), in_repeat)?;
            optional_number_range(node, "size", 10.0, 48.0, path)?;
            optional_tone_or_binding(node, "tone", TONES, path, in_repeat)?;
        }
        "gauge" => {
            reject_unknown(
                node,
                path,
                &[
                    "version",
                    "type",
                    "value",
                    "min",
                    "max",
                    "style",
                    "size",
                    "thickness",
                    "label",
                    "value_text",
                    "sublabel",
                    "tone",
                    "warn_at",
                    "danger_at",
                    "ticks",
                ],
            )?;
            validate_number_or_binding(
                required(node, "value", path)?,
                &format!("{path}.value"),
                in_repeat,
            )?;
            if let Some(min) = node.get("min") {
                validate_number_or_binding(min, &format!("{path}.min"), in_repeat)?;
            }
            if let Some(max) = node.get("max") {
                validate_number_or_binding(max, &format!("{path}.max"), in_repeat)?;
            }
            optional_enum(node, "style", &["arc", "semi", "ring"], path)?;
            optional_number_range(node, "size", 56.0, 220.0, path)?;
            optional_number_range(node, "thickness", 4.0, 20.0, path)?;
            optional_interpolated_string(node, "label", path, in_repeat)?;
            optional_interpolated_string(node, "value_text", path, in_repeat)?;
            optional_interpolated_string(node, "sublabel", path, in_repeat)?;
            optional_tone_or_binding(node, "tone", TONES, path, in_repeat)?;
            optional_threshold(node, "warn_at", path, in_repeat)?;
            optional_threshold(node, "danger_at", path, in_repeat)?;
            optional_bool(node, "ticks", path)?;
        }
        "progress" => {
            reject_unknown(
                node,
                path,
                &[
                    "version",
                    "type",
                    "value",
                    "max",
                    "label",
                    "value_text",
                    "height",
                    "tone",
                    "warn_at",
                    "danger_at",
                    "segments",
                ],
            )?;
            let has_value = node.get("value").is_some();
            let has_segments = node.get("segments").is_some();
            if !has_value && !has_segments {
                return Err(format!("{path} requires either value or segments"));
            }
            if let Some(value) = node.get("value") {
                validate_number_or_binding(value, &format!("{path}.value"), in_repeat)?;
            }
            if let Some(segments) = node.get("segments") {
                validate_segments(segments, &format!("{path}.segments"), in_repeat)?;
            }
            if let Some(max) = node.get("max") {
                validate_number_or_binding(max, &format!("{path}.max"), in_repeat)?;
                if matches!(max, Value::Num(n) if *n <= 0.0) {
                    return Err(format!("{path}.max must be greater than zero"));
                }
            }
            optional_interpolated_string(node, "label", path, in_repeat)?;
            optional_interpolated_string(node, "value_text", path, in_repeat)?;
            optional_number_range(node, "height", 3.0, 14.0, path)?;
            optional_tone_or_binding(node, "tone", TONES, path, in_repeat)?;
            optional_threshold(node, "warn_at", path, in_repeat)?;
            optional_threshold(node, "danger_at", path, in_repeat)?;
        }
        "chart" => {
            reject_unknown(
                node,
                path,
                &[
                    "version",
                    "type",
                    "values",
                    "style",
                    "height",
                    "tone",
                    "label",
                    "value_text",
                    "unit",
                    "min",
                    "max",
                    "show_bounds",
                ],
            )?;
            validate_values(
                required(node, "values", path)?,
                &format!("{path}.values"),
                in_repeat,
            )?;
            optional_enum(node, "style", &["line", "area", "bar", "spark"], path)?;
            optional_number_range(node, "height", 20.0, 240.0, path)?;
            optional_tone_or_binding(node, "tone", TONES, path, in_repeat)?;
            optional_interpolated_string(node, "label", path, in_repeat)?;
            optional_interpolated_string(node, "value_text", path, in_repeat)?;
            optional_interpolated_string(node, "unit", path, in_repeat)?;
            if let Some(min) = node.get("min") {
                validate_number_or_binding(min, &format!("{path}.min"), in_repeat)?;
            }
            if let Some(max) = node.get("max") {
                validate_number_or_binding(max, &format!("{path}.max"), in_repeat)?;
            }
            optional_bool(node, "show_bounds", path)?;
        }
        "svg" => {
            reject_unknown(
                node,
                path,
                &[
                    "version", "type", "markup", "file", "height", "width", "align", "label",
                    "tone",
                ],
            )?;
            let has_markup = node.get("markup").is_some();
            let has_file = node.get("file").is_some();
            if has_markup == has_file {
                return Err(format!(
                    "{path} requires exactly one of markup or file"
                ));
            }
            if let Some(markup_val) = node.get("markup") {
                let Some(markup) = markup_val.as_str() else {
                    return Err(format!("{path}.markup must be a string"));
                };
                if markup.trim().is_empty() {
                    return Err(format!("{path}.markup must not be empty"));
                }
                if markup.chars().count() > MAX_SVG_CHARS {
                    return Err(format!("{path}.markup exceeds {MAX_SVG_CHARS} characters"));
                }
                if !markup.to_ascii_lowercase().contains("<svg") {
                    return Err(format!("{path}.markup must contain an <svg> element"));
                }
                validate_interpolation(markup, &format!("{path}.markup"), in_repeat)?;
            }
            if let Some(file_val) = node.get("file") {
                let Some(file) = file_val.as_str() else {
                    return Err(format!("{path}.file must be a string"));
                };
                validate_workspace_relative_file(file, "svg", &format!("{path}.file"))?;
            }
            optional_number_range(node, "height", 16.0, 240.0, path)?;
            optional_number_range(node, "width", 16.0, 400.0, path)?;
            optional_enum(node, "align", &["left", "center", "right"], path)?;
            optional_interpolated_string(node, "label", path, in_repeat)?;
            optional_tone_or_binding(node, "tone", TONES, path, in_repeat)?;
        }
        "button" => {
            reject_unknown(
                node,
                path,
                &["version", "type", "label", "action", "style", "icon"],
            )?;
            validate_interpolation(
                required_string(node, "label", path)?,
                &format!("{path}.label"),
                in_repeat,
            )?;
            optional_enum(node, "style", &["ghost", "subtle", "primary"], path)?;
            if let Some(icon_val) = node.get("icon") {
                let Some(icon_name) = icon_val.as_str() else {
                    return Err(format!("{path}.icon must be a string"));
                };
                validate_icon_name(icon_name, &format!("{path}.icon"), in_repeat)?;
            }
            let action = required(node, "action", path)?;
            if !matches!(action, Value::Obj(_)) {
                return Err(format!("{path}.action must be an object"));
            }
            let action_type = required_string(action, "type", &format!("{path}.action"))?;
            match action_type {
                "refresh" => reject_unknown(action, &format!("{path}.action"), &["type"])?,
                "compose" => {
                    reject_unknown(action, &format!("{path}.action"), &["type", "text"])?;
                    validate_interpolation(
                        required_string(action, "text", &format!("{path}.action"))?,
                        &format!("{path}.action.text"),
                        in_repeat,
                    )?;
                }
                "open_file" => {
                    reject_unknown(action, &format!("{path}.action"), &["type", "path", "line"])?;
                    validate_interpolation(
                        required_string(action, "path", &format!("{path}.action"))?,
                        &format!("{path}.action.path"),
                        in_repeat,
                    )?;
                    if let Some(line) = action.get("line") {
                        validate_number_or_binding(
                            line,
                            &format!("{path}.action.line"),
                            in_repeat,
                        )?;
                    }
                }
                "open_url" => {
                    reject_unknown(action, &format!("{path}.action"), &["type", "url"])?;
                    let url = required_string(action, "url", &format!("{path}.action"))?;
                    validate_interpolation(url, &format!("{path}.action.url"), in_repeat)?;
                    if !url.starts_with("{{")
                        && !(url.starts_with("https://") || url.starts_with("http://"))
                    {
                        return Err(format!(
                            "{path}.action.url must start with http:// or https://"
                        ));
                    }
                }
                _ => {
                    return Err(format!(
                        "{path}.action.type must be refresh, compose, open_file, or open_url"
                    ))
                }
            }
        }
        _ => {
            return Err(format!(
                "{path}.type must be column, row, grid, surface, divider, spacer, repeat, text, metric, kv, badge, icon, gauge, progress, chart, svg, or button"
            ))
        }
    }
    Ok(())
}

fn validate_children<'a>(node: &'a Value, path: &str) -> Result<&'a [Value], String> {
    let children = required_array(node, "children", path)?;
    if children.is_empty() || children.len() > 32 {
        return Err(format!("{path}.children must contain 1 to 32 nodes"));
    }
    Ok(children)
}

fn required<'a>(node: &'a Value, key: &str, path: &str) -> Result<&'a Value, String> {
    node.get(key)
        .ok_or_else(|| format!("{path}.{key} is required"))
}

fn required_string<'a>(node: &'a Value, key: &str, path: &str) -> Result<&'a str, String> {
    let value = required(node, key, path)?;
    let Some(text) = value.as_str() else {
        return Err(format!("{path}.{key} must be a string"));
    };
    if text.trim().is_empty() {
        return Err(format!("{path}.{key} must not be empty"));
    }
    if text.chars().count() > MAX_TEXT_CHARS {
        return Err(format!("{path}.{key} exceeds {MAX_TEXT_CHARS} characters"));
    }
    Ok(text)
}

fn required_number(node: &Value, key: &str, path: &str) -> Result<f64, String> {
    let value = required(node, key, path)?;
    match value {
        Value::Num(n) if n.is_finite() => Ok(*n),
        _ => Err(format!("{path}.{key} must be a number")),
    }
}

fn optional_number_range(
    node: &Value,
    key: &str,
    lo: f64,
    hi: f64,
    path: &str,
) -> Result<(), String> {
    if node.get(key).is_some() {
        let v = required_number(node, key, path)?;
        if !(lo..=hi).contains(&v) {
            return Err(format!("{path}.{key} must be between {lo} and {hi}"));
        }
    }
    Ok(())
}

fn required_array<'a>(node: &'a Value, key: &str, path: &str) -> Result<&'a [Value], String> {
    required(node, key, path)?
        .as_arr()
        .ok_or_else(|| format!("{path}.{key} must be an array"))
}

fn reject_unknown(node: &Value, path: &str, allowed: &[&str]) -> Result<(), String> {
    if let Value::Obj(pairs) = node {
        if let Some((key, _)) = pairs
            .iter()
            .find(|(key, _)| !allowed.contains(&key.as_str()))
        {
            return Err(format!("{path}.{key} is not supported"));
        }
    }
    Ok(())
}

fn optional_enum(node: &Value, key: &str, allowed: &[&str], path: &str) -> Result<(), String> {
    if let Some(value) = node.get(key) {
        let Some(text) = value.as_str() else {
            return Err(format!("{path}.{key} must be a string"));
        };
        if !allowed.contains(&text) {
            return Err(format!(
                "{path}.{key} must be one of {}",
                allowed.join(", ")
            ));
        }
    }
    Ok(())
}

fn optional_tone_or_binding(
    node: &Value,
    key: &str,
    allowed: &[&str],
    path: &str,
    in_repeat: bool,
) -> Result<(), String> {
    if let Some(value) = node.get(key) {
        let Some(text) = value.as_str() else {
            return Err(format!("{path}.{key} must be a string"));
        };
        let trimmed = text.trim();
        if is_binding(trimmed) {
            validate_binding(trimmed, &format!("{path}.{key}"), in_repeat)?;
        } else if !allowed.contains(&trimmed) {
            return Err(format!(
                "{path}.{key} must be one of {} or a binding",
                allowed.join(", ")
            ));
        }
    }
    Ok(())
}

fn validate_icon_name(name: &str, path: &str, in_repeat: bool) -> Result<(), String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(format!("{path} must not be empty"));
    }
    if is_binding(trimmed) {
        return validate_binding(trimmed, path, in_repeat);
    }
    if !WIDGET_ICONS.contains(&trimmed) {
        return Err(format!(
            "{path} must be a known icon name ({}) or a binding",
            WIDGET_ICONS.join(", ")
        ));
    }
    Ok(())
}

fn optional_threshold(node: &Value, key: &str, path: &str, in_repeat: bool) -> Result<(), String> {
    if let Some(value) = node.get(key) {
        validate_number_or_binding(value, &format!("{path}.{key}"), in_repeat)?;
        if matches!(value, Value::Num(n) if !(0.0..=100.0).contains(n)) {
            return Err(format!(
                "{path}.{key} must be a percentage between 0 and 100"
            ));
        }
    }
    Ok(())
}

fn validate_segments(value: &Value, path: &str, in_repeat: bool) -> Result<(), String> {
    match value {
        Value::Str(s) if is_binding(s.trim()) => validate_binding(s.trim(), path, in_repeat),
        Value::Arr(items) if !items.is_empty() && items.len() <= 8 => {
            for (idx, seg) in items.iter().enumerate() {
                let sp = format!("{path}[{idx}]");
                if !matches!(seg, Value::Obj(_)) {
                    return Err(format!("{sp} must be an object"));
                }
                reject_unknown(seg, &sp, &["value", "tone", "label"])?;
                validate_number_or_binding(
                    required(seg, "value", &sp)?,
                    &format!("{sp}.value"),
                    in_repeat,
                )?;
                optional_tone_or_binding(seg, "tone", TONES, &sp, in_repeat)?;
                optional_interpolated_string(seg, "label", &sp, in_repeat)?;
            }
            Ok(())
        }
        Value::Arr(_) => Err(format!("{path} must contain 1 to 8 segments")),
        _ => Err(format!(
            "{path} must be an array of segments or a binding such as {{{{segments}}}}"
        )),
    }
}

fn validate_display_value(value: &Value, path: &str, in_repeat: bool) -> Result<(), String> {
    match value {
        Value::Str(text) => {
            if text.trim().is_empty() {
                return Err(format!("{path} must not be empty"));
            }
            if text.chars().count() > MAX_TEXT_CHARS {
                return Err(format!("{path} exceeds {MAX_TEXT_CHARS} characters"));
            }
            validate_interpolation(text, path, in_repeat)
        }
        Value::Num(n) if n.is_finite() => Ok(()),
        Value::Bool(_) => Ok(()),
        _ => Err(format!("{path} must be a string, number, or boolean")),
    }
}

fn optional_bool(node: &Value, key: &str, path: &str) -> Result<(), String> {
    if node
        .get(key)
        .is_some_and(|value| !matches!(value, Value::Bool(_)))
    {
        return Err(format!("{path}.{key} must be a boolean"));
    }
    Ok(())
}

fn optional_interpolated_string(
    node: &Value,
    key: &str,
    path: &str,
    in_repeat: bool,
) -> Result<(), String> {
    if node.get(key).is_some() {
        validate_interpolation(
            required_string(node, key, path)?,
            &format!("{path}.{key}"),
            in_repeat,
        )?;
    }
    Ok(())
}

fn validate_number_or_binding(value: &Value, path: &str, in_repeat: bool) -> Result<(), String> {
    match value {
        Value::Num(n) if n.is_finite() => Ok(()),
        Value::Str(s) if is_binding(s.trim()) => validate_binding(s.trim(), path, in_repeat),
        _ => Err(format!(
            "{path} must be a number or a binding such as {{{{cpu}}}}"
        )),
    }
}

fn validate_values(value: &Value, path: &str, in_repeat: bool) -> Result<(), String> {
    match value {
        Value::Str(s) if is_binding(s.trim()) => validate_binding(s.trim(), path, in_repeat),
        Value::Arr(values) if !values.is_empty() && values.len() <= 120 => {
            if values
                .iter()
                .all(|value| matches!(value, Value::Num(n) if n.is_finite()))
            {
                Ok(())
            } else {
                Err(format!("{path} must contain only numbers"))
            }
        }
        Value::Arr(_) => Err(format!("{path} must contain 1 to 120 values")),
        _ => Err(format!(
            "{path} must be a numeric array or a binding such as {{{{series}}}}"
        )),
    }
}

fn validate_items(value: &Value, path: &str, in_repeat: bool) -> Result<(), String> {
    match value {
        Value::Str(s) if is_binding(s.trim()) => validate_binding(s.trim(), path, in_repeat),
        Value::Arr(items) if items.len() <= 50 => Ok(()),
        Value::Arr(_) => Err(format!("{path} may contain at most 50 items")),
        _ => Err(format!(
            "{path} must be an array or a binding such as {{{{workers}}}}"
        )),
    }
}

fn validate_interpolation(text: &str, path: &str, in_repeat: bool) -> Result<(), String> {
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            return Err(format!("{path} has an unclosed binding"));
        };
        validate_key(after[..end].trim(), path, in_repeat)?;
        rest = &after[end + 2..];
    }
    if rest.contains("}}") || (text.contains("}}") && !text.contains("{{")) {
        return Err(format!(
            "{path} has a closing binding without an opening binding"
        ));
    }
    Ok(())
}

fn is_binding(text: &str) -> bool {
    text.starts_with("{{")
        && text.ends_with("}}")
        && text.matches("{{").count() == 1
        && text.matches("}}").count() == 1
}

fn validate_binding(text: &str, path: &str, in_repeat: bool) -> Result<(), String> {
    if !is_binding(text) {
        return Err(format!("{path} must use one binding such as {{{{cpu}}}}"));
    }
    validate_key(text[2..text.len() - 2].trim(), path, in_repeat)
}

fn validate_key(key: &str, path: &str, in_repeat: bool) -> Result<(), String> {
    let valid = !key.is_empty()
        && key.split('.').all(|part| {
            !part.is_empty()
                && part
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        });
    if !valid {
        return Err(format!("{path} has an invalid binding key"));
    }
    if (key == "item" || key.starts_with("item.")) && !in_repeat {
        return Err(format!("{path} uses item bindings outside repeat"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json;

    #[test]
    fn validates_layout_and_repeat_bindings() {
        let view = json::parse(
            r#"{"version":1,"type":"column","children":[{"type":"text","size":"title","text":"CPU {{cpu.name}}"},{"type":"progress","value":"{{cpu.load}}","max":100},{"type":"repeat","items":"{{workers}}","template":{"type":"row","children":[{"type":"text","text":"{{item.name}}"},{"type":"chart","values":"{{item.history}}","style":"line"}]}}]}"#,
        )
        .unwrap();
        assert_eq!(validate_widget_view(&view), Ok(()));
    }

    #[test]
    fn validates_gauge_svg_segments_grid_surface_and_metrics() {
        let view = json::parse(
            r#"{
              "version": 1,
              "type": "column",
              "gap": 10,
              "children": [
                {
                  "type": "row",
                  "weights": [1.1, 1.3],
                  "align": "center",
                  "children": [
                    {
                      "type": "gauge",
                      "value": "{{vram.used_gb}}",
                      "max": "{{vram.total_gb}}",
                      "style": "arc",
                      "size": 116,
                      "thickness": 9,
                      "label": "VRAM",
                      "value_text": "{{vram.used_gb}} GB",
                      "sublabel": "{{vram.pct}}% of {{vram.total_gb}}",
                      "warn_at": 75,
                      "danger_at": 90,
                      "ticks": true
                    },
                    {
                      "type": "column",
                      "gap": 6,
                      "children": [
                        {"type": "kv", "label": "Temp", "value": "{{gpu.temp_c}}°C", "dot": "{{gpu.temp_tone}}"},
                        {"type": "kv", "label": "Power", "value": "{{gpu.power_w}} W"},
                        {"type": "badge", "text": "{{gpu.state}}", "tone": "ok", "dot": true}
                      ]
                    }
                  ]
                },
                {"type": "divider"},
                {
                  "type": "progress",
                  "label": "Allocation",
                  "value_text": "{{vram.used_gb}} / {{vram.total_gb}} GB",
                  "max": "{{vram.total_gb}}",
                  "segments": [
                    {"value": "{{vram.model_gb}}", "tone": "accent", "label": "Model"},
                    {"value": "{{vram.kv_gb}}", "tone": "ok", "label": "KV cache"}
                  ]
                },
                {
                  "type": "surface",
                  "tone": "subtle",
                  "padding": 8,
                  "children": [
                    {
                      "type": "grid",
                      "columns": 2,
                      "children": [
                        {"type": "metric", "label": "Util", "value": "{{gpu.util}}", "unit": "%"},
                        {"type": "svg", "height": 48, "markup": "<svg viewBox='0 0 48 48'><circle cx='24' cy='24' r='16' fill='none' stroke='var(--accent)' stroke-width='3'/></svg>"}
                      ]
                    }
                  ]
                },
                {"type": "chart", "values": "{{gpu.history}}", "style": "area", "min": 0, "max": 100, "unit": "%", "height": 46},
                {"type": "button", "label": "Refresh", "icon": "refresh", "style": "subtle", "action": {"type": "refresh"}}
              ]
            }"#,
        )
        .unwrap();
        assert_eq!(validate_widget_view(&view), Ok(()));
    }

    #[test]
    fn rejects_invalid_layout_nodes_and_bindings() {
        for raw in [
            r#"{"version":1,"type":"column","children":[{"type":"mystery"}]}"#,
            r#"{"version":1,"type":"chart","values":[1,"bad"]}"#,
            r#"{"version":1,"type":"text","text":"{{item.name}}"}"#,
            r#"{"version":1,"type":"button","label":"Go","action":{"type":"open_url","url":"javascript:alert(1)"}}"#,
            r#"{"version":1,"type":"gauge","value":50,"warn_at":150}"#,
            r#"{"version":1,"type":"svg","markup":"<div>not svg</div>"}"#,
            r#"{"version":1,"type":"svg","file":"../escape.svg"}"#,
            r#"{"version":1,"type":"row","weights":[1],"children":[{"type":"text","text":"a"},{"type":"text","text":"b"}]}"#,
            r#"{"version":1,"type":"grid","columns":5,"children":[{"type":"text","text":"a"}]}"#,
            r#"{"version":1,"type":"icon","name":"nonexistent"}"#,
        ] {
            assert!(
                validate_widget_view(&json::parse(raw).unwrap()).is_err(),
                "{raw}"
            );
        }
    }

    #[test]
    fn limits_file_sources_to_workspace_json_paths() {
        assert!(validate_widget_file("views/status.json").is_ok());
        assert!(validate_widget_file("../outside.json").is_err());
        assert!(validate_widget_file("/tmp/view.json").is_err());
        assert!(validate_widget_file("view.html").is_err());
    }
}
