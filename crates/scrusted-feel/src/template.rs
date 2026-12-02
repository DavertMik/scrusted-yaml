//! Text with `{{ }}` (SPEC 3.7).

use std::sync::Arc;

use crate::Formula;
use crate::parser::ParseError;

/// One piece of a template.
#[derive(Debug, Clone)]
pub enum TemplatePart {
    /// Text as written.
    Text(Arc<str>),
    /// A formula between `{{` and `}}`.
    Formula(Formula),
}

/// A text with formulas in it.
#[derive(Debug, Clone)]
pub struct Template {
    source: Arc<str>,
    parts: Vec<TemplatePart>,
}

impl Template {
    /// True when a text holds `{{`, so it is read as a template.
    pub fn holds(text: &str) -> bool {
        text.contains("{{")
    }

    /// Splits a text at its `{{ }}`. Each formula is parsed.
    pub fn parse(source: &str) -> Result<Template, ParseError> {
        let mut parts = Vec::new();
        let bytes = source.as_bytes();
        let mut text_start = 0;
        let mut i = 0;
        while i + 1 < bytes.len() {
            if bytes[i] == b'{' && bytes[i + 1] == b'{' {
                let open = i;
                let body_start = i + 2;
                let close = find_close(source, body_start).ok_or_else(|| ParseError {
                    message: "\"{{\" is not closed with \"}}\"".into(),
                    span: crate::Span::new(open, source.len()),
                })?;
                let body = &source[body_start..close];
                let trimmed = body.trim_start();
                if trimmed.starts_with('#') || trimmed.starts_with('/') {
                    return Err(ParseError {
                        message: "{{#if}} and {{#loop}} are not supported in text: use $if! and $each!".into(),
                        span: crate::Span::new(open, close + 2),
                    });
                }
                if open > text_start {
                    parts.push(TemplatePart::Text(source[text_start..open].into()));
                }
                let formula = Formula::parse(body).map_err(|e| ParseError {
                    message: format!("in {{{{{body}}}}}: {}", e.message),
                    span: crate::Span::new(body_start + e.span.start, body_start + e.span.end),
                })?;
                parts.push(TemplatePart::Formula(formula));
                i = close + 2;
                text_start = i;
                continue;
            }
            i += 1;
        }
        if text_start < source.len() {
            parts.push(TemplatePart::Text(source[text_start..].into()));
        }
        Ok(Template { source: source.into(), parts })
    }

    /// The text as written.
    pub fn source(&self) -> &str {
        &self.source
    }

    /// The pieces, in order.
    pub fn parts(&self) -> &[TemplatePart] {
        &self.parts
    }

    /// The formulas, in order.
    pub fn formulas(&self) -> impl Iterator<Item = &Formula> {
        self.parts.iter().filter_map(|p| match p {
            TemplatePart::Formula(f) => Some(f),
            TemplatePart::Text(_) => None,
        })
    }
}

/// The first `}}` outside a text literal and outside `{ }` of the formula.
fn find_close(source: &str, from: usize) -> Option<usize> {
    let bytes = source.as_bytes();
    let mut depth = 0usize;
    let mut in_text = false;
    let mut i = from;
    while i < bytes.len() {
        let b = bytes[i];
        if in_text {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == b'"' {
                in_text = false;
            }
        } else if b == b'"' {
            in_text = true;
        } else if b == b'{' {
            depth += 1;
        } else if b == b'}' {
            if depth == 0 && i + 1 < bytes.len() && bytes[i + 1] == b'}' {
                return Some(i);
            }
            depth = depth.saturating_sub(1);
        }
        i += 1;
    }
    None
}
