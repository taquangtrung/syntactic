//! What a match's groups fill in: the scope names a rule gives with
//! `$n` in them, and a region's `end` or `while` written with references
//! to its `begin`'s groups.

use std::sync::Arc;

use super::grammar::{self, Name};
use super::regex::{self, Groups};
use super::scope::Scopes;

// ========================================================================
// Functions
// ========================================================================

/// `base` with the scopes of `name` pushed, filled from `groups` of `text`.
pub(crate) fn push_name(base: &Scopes, name: &Name, text: &str, groups: &Groups) -> Scopes {
    match name {
        Name::None => base.clone(),
        Name::Fixed(scopes) => scopes
            .iter()
            .fold(base.clone(), |stack, scope| stack.push(scope.clone())),
        Name::WithCaptures(template) => fill_name(template, text, groups)
            .split(' ')
            .fold(base.clone(), |stack, scope| stack.push(Arc::from(scope))),
    }
}

/// `template` with each `$n`, `${n:/downcase}`, and `${n:/upcase}`
/// replaced by group `n`'s text, its leading dots dropped; a reference past
/// the match's groups is left as written.
pub(crate) fn fill_name(template: &str, text: &str, groups: &Groups) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(at) = rest.find('$') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let digits = after.bytes().take_while(u8::is_ascii_digit).count();
        let (group, command, len) = if digits > 0 {
            (after[..digits].parse().ok(), None, digits)
        } else if let Some((group, command, len)) =
            after.strip_prefix('{').and_then(grammar::capture_command)
        {
            (Some(group), Some(command), len + 1)
        } else {
            out.push('$');
            rest = after;
            continue;
        };
        match group.filter(|&group: &usize| group < groups.len()) {
            Some(group) => {
                let value = groups[group].map_or("", |(start, end)| &text[start..end]);
                let value = value.trim_start_matches('.');
                match command {
                    Some("downcase") => out.push_str(&value.to_lowercase()),
                    Some("upcase") => out.push_str(&value.to_uppercase()),
                    _ => out.push_str(value),
                }
            }
            None => out.push_str(&rest[at..at + 1 + len]),
        }
        rest = &after[len..];
    }
    out.push_str(rest);
    out
}

/// `source` with each `\n` replaced by group `n`'s text of `text`, escaped
/// to match literally: a region's `end` filled from its `begin` match.
pub(crate) fn fill_pattern(source: &str, text: &str, groups: &Groups) -> String {
    let mut out = String::with_capacity(source.len());
    let mut rest = source;
    while let Some(at) = rest.find('\\') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let digits = after.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 {
            out.push('\\');
            rest = after;
            continue;
        }
        let value = after[..digits]
            .parse::<usize>()
            .ok()
            .and_then(|group| groups.get(group).copied().flatten())
            .map_or("", |(start, end)| &text[start..end]);
        out.push_str(&regex::escape(value));
        rest = &after[digits..];
    }
    out.push_str(rest);
    out
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn groups(spans: &[Option<(usize, usize)>]) -> Groups {
        spans.to_vec()
    }

    #[test]
    fn test_scope_names_are_filled_from_groups() {
        let text = "fn .Main";
        let groups = groups(&[Some((0, 8)), Some((0, 2)), Some((3, 8))]);
        assert_eq!(fill_name("entity.$1.x", text, &groups), "entity.fn.x");
        assert_eq!(fill_name("a.${2:/downcase}", text, &groups), "a.main");
        assert_eq!(fill_name("a.$9", text, &groups), "a.$9", "no such group");
        assert_eq!(fill_name("cost.$", text, &groups), "cost.$");
    }

    #[test]
    fn test_back_references_resolve_to_escaped_text() {
        let text = "<<EOF.";
        let groups = groups(&[Some((0, 6)), Some((2, 6))]);
        assert_eq!(fill_pattern(r"^\1$", text, &groups), r"^EOF\.$");
        assert_eq!(fill_pattern(r"\\s", text, &groups), r"\\s");
    }
}
