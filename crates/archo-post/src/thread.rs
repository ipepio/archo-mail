//! Contexto de hilo para el asistente de IA, sin GTK ni estado de cuenta.

use super::Letter;

pub(crate) const MAX_MESSAGE_CHARS: usize = 8_000;
pub(crate) const MAX_ID_CHARS: usize = 250;
pub(crate) const MAX_REFERENCES: usize = 32;
const MAX_ANCESTORS: usize = 2;

fn forbidden(c: char) -> bool {
    matches!(
        c,
        '\u{200b}'..='\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{2069}'
            | '\u{061c}'
            | '\u{feff}'
    )
}

/// Identificador de cabecera sin ángulos, sin controles y con longitud acotada.
pub(crate) fn normalize_id(raw: &str) -> Option<String> {
    let raw = raw.trim();
    let raw = raw
        .strip_prefix('<')
        .and_then(|s| s.strip_suffix('>'))
        .unwrap_or(raw);
    if raw.is_empty() || raw.chars().count() > MAX_ID_CHARS {
        return None;
    }
    if raw
        .chars()
        .any(|c| c.is_control() || c.is_whitespace() || forbidden(c) || matches!(c, '<' | '>'))
    {
        return None;
    }
    Some(raw.to_string())
}

pub(crate) fn clip_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    if max == 0 {
        return String::new();
    }
    let mut out: String = text.chars().take(max - 1).collect();
    out.push('…');
    out
}

pub(crate) fn sanitize(raw: &str, keep_newlines: bool) -> String {
    let mut out = String::with_capacity(raw.len().min(MAX_MESSAGE_CHARS * 4));
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                out.push(if keep_newlines { '\n' } else { ' ' });
            }
            '\n' | '\u{2028}' | '\u{2029}' => {
                out.push(if keep_newlines { '\n' } else { ' ' });
            }
            '\t' if keep_newlines => out.push('\t'),
            c if c.is_control() || forbidden(c) => {}
            c => out.push(c),
        }
    }
    out
}

fn message(letter: &Letter) -> String {
    let subject = sanitize(&letter.subject, false);
    let body = match &letter.content {
        Some(content) if !content.text.is_empty() => content.text.as_str(),
        _ => letter.excerpt.as_str(),
    };
    let text = format!("Asunto: {}\n\n{}", subject.trim(), sanitize(body, true));
    clip_chars(&text, MAX_MESSAGE_CHARS)
}

/// Mensajes del hilo del seleccionado, de más antiguo a seleccionado, en texto plano.
/// Solo enlaza por identificadores explícitos de la misma cuenta, sin asunto ni ciclos.
pub fn thread_context(inbox: &[Letter], selected: usize) -> Vec<String> {
    if selected >= inbox.len() {
        return Vec::new();
    }
    let mut ids: Vec<(String, Option<usize>)> = Vec::new();
    for (index, letter) in inbox.iter().enumerate() {
        let Some(id) = letter.message_id.as_deref().and_then(normalize_id) else {
            continue;
        };
        match ids.iter_mut().find(|(known, _)| known == &id) {
            Some((_, slot)) => *slot = None,
            None => ids.push((id, Some(index))),
        }
    }
    let resolve = |raw: &str| -> Option<usize> {
        let id = normalize_id(raw)?;
        ids.iter()
            .find(|(known, _)| known == &id)
            .and_then(|(_, slot)| *slot)
    };
    let mut chain = Vec::new();
    let mut seen = vec![selected];
    let mut current = selected;
    for _ in 0..MAX_ANCESTORS {
        let parent = inbox[current].references.iter().rev().find_map(|raw| {
            let index = resolve(raw)?;
            (!seen.contains(&index)).then_some(index)
        });
        let Some(index) = parent else {
            break;
        };
        seen.push(index);
        chain.push(index);
        current = index;
    }
    chain.reverse();
    chain.push(selected);
    chain.into_iter().map(|i| message(&inbox[i])).collect()
}
