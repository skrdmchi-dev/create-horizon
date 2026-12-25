//! 0.4.1: JEI 26.3's search completion (`SearchCompletionOverlay`): while the search box has
//! text, a list under or over it suggests the search prefixes (`@` mod, `#` tag, `$` tooltip,
//! `%` creative tab, `^` colour, `&` id) with their descriptions, the `-` (NOT) and `|` (OR)
//! operators, and, after a prefix, the values it can take (mod names, tags, ids…); with no
//! prefix, item names. Up/Down choose, Tab or Enter (or a click) puts it in, Escape hides it.
//!
//! Pure text logic here (tested); drawing and keys are in `lib.rs`.

/// What a suggestion is (`CandidateCategory`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Prefix,
    Operator,
    Dynamic,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Candidate {
    /// What replaces the token being typed.
    pub insertion: String,
    /// What the row shows.
    pub display: String,
    /// The description's translation key (prefixes and operators; dynamic rows show the
    /// prefix's description too).
    pub desc: Option<&'static str>,
    pub kind: Kind,
}

/// A search prefix: its character, its description key, and whether its mode lets it be used.
#[derive(Clone, Copy, Debug)]
pub struct Prefix {
    pub ch: char,
    pub desc: &'static str,
    pub enabled: bool,
}

/// JEI's prefixes, in its order, with their completion descriptions.
pub const PREFIXES: [(char, &str); 6] = [
    ('@', "jei.search.completion.prefix.modName"),
    ('#', "jei.search.completion.prefix.tag"),
    ('$', "jei.search.completion.prefix.tooltip"),
    ('%', "jei.search.completion.prefix.creativeTab"),
    ('^', "jei.search.completion.prefix.color"),
    ('&', "jei.search.completion.prefix.identifier"),
];

/// How many dynamic suggestions are made at most (JEI loads them 100 at a time).
pub const DYNAMIC_LIMIT: usize = 100;

/// The token the cursor (at the text's end) is in: after the last space or `|`.
pub fn current_token(text: &str) -> &str {
    let start = text.rfind(|c: char| c.is_whitespace() || c == '|').map_or(0, |i| i + 1);
    &text[start..]
}

/// Whether a search term comes before the token (an OR operator needs one).
pub fn has_term_before(text: &str) -> bool {
    let token = current_token(text);
    let before = &text[..text.len() - token.len()];
    before.split(|c: char| c.is_whitespace() || c == '|').any(|t| !t.is_empty() && t != "-")
}

/// The suggestions for `text`. `values(prefix)` lists the values a prefix can take (lower
/// case); `names` the item names (lower case) for text with no prefix.
pub fn candidates(text: &str, prefixes: &[Prefix], values: &dyn Fn(char) -> Vec<String>, names: &[String]) -> Vec<Candidate> {
    let mut out = Vec::new();
    if text.trim().is_empty() {
        return out;
    }
    let raw = current_token(text);
    // A leading '-' (NOT) stays in front of whatever is chosen.
    let token = if raw.len() > 1 { raw.strip_prefix('-').unwrap_or(raw) } else { raw };
    let first = token.chars().next();
    if let Some(p) = first.and_then(|c| prefixes.iter().find(|p| p.ch == c && p.enabled)) {
        // After a prefix: its values that start with what follows (quotes allowed).
        let rest = token[p.ch.len_utf8()..].trim_start_matches('"').to_lowercase();
        let quoted = token[p.ch.len_utf8()..].starts_with('"');
        for v in values(p.ch) {
            if out.len() >= DYNAMIC_LIMIT {
                break;
            }
            if v.to_lowercase().starts_with(&rest) {
                let ins = if quoted || v.contains(' ') { format!("{}\"{v}\"", p.ch) } else { format!("{}{v}", p.ch) };
                if ins != token && !out.iter().any(|c: &Candidate| c.insertion == ins) {
                    out.push(Candidate { insertion: ins, display: v.clone(), desc: Some(p.desc), kind: Kind::Dynamic });
                }
            }
        }
        return out;
    }
    // The prefixes that start with the token (all of them for an empty token).
    for p in prefixes.iter().filter(|p| p.enabled) {
        let s = p.ch.to_string();
        if s.starts_with(token) {
            out.push(Candidate { insertion: s.clone(), display: s, desc: Some(p.desc), kind: Kind::Prefix });
        }
    }
    if "-".starts_with(raw) {
        out.push(Candidate { insertion: "-".into(), display: "-".into(), desc: Some("jei.search.completion.operator.not"), kind: Kind::Operator });
    }
    if raw.is_empty() && has_term_before(text) {
        out.push(Candidate { insertion: "|".into(), display: "|".into(), desc: Some("jei.search.completion.operator.or"), kind: Kind::Operator });
    }
    // No prefix: item names that start with the token.
    if !token.is_empty() {
        let low = token.trim_start_matches('"').to_lowercase();
        let mut n = 0;
        for name in names {
            if n >= DYNAMIC_LIMIT {
                break;
            }
            if name.starts_with(&low) && *name != low {
                let ins = if name.contains(' ') { format!("\"{name}\"") } else { name.clone() };
                if !out.iter().any(|c: &Candidate| c.insertion == ins) {
                    out.push(Candidate { insertion: ins, display: name.clone(), desc: None, kind: Kind::Dynamic });
                    n += 1;
                }
            }
        }
    }
    out
}

/// The text with the token at its end replaced by `c` (an operator is added where the cursor
/// is). A value ends with a space, ready for the next term.
pub fn accept(text: &str, c: &Candidate) -> String {
    if c.kind == Kind::Operator {
        let token = current_token(text);
        // "-" typed already: it is the operator itself.
        if c.insertion == "-" && token == "-" {
            return text.to_string();
        }
        let mut s = text[..text.len() - token.len()].to_string();
        s.push_str(&c.insertion);
        if c.insertion == "|" {
            return s;
        }
        s.push_str(token);
        return s;
    }
    let raw = current_token(text);
    let keep_not = raw.starts_with('-') && raw.len() > 1;
    let mut s = text[..text.len() - raw.len()].to_string();
    if keep_not {
        s.push('-');
    }
    s.push_str(&c.insertion);
    if c.kind == Kind::Dynamic {
        s.push(' ');
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pre() -> Vec<Prefix> {
        PREFIXES.iter().map(|&(ch, desc)| Prefix { ch, desc, enabled: !matches!(ch, '^' | '&' | '%') }).collect()
    }

    fn mods(c: char) -> Vec<String> {
        match c {
            '@' => vec!["minecraft".into(), "jei".into()],
            '#' => vec!["minecraft:planks".into(), "minecraft:logs".into()],
            _ => vec![],
        }
    }

    #[test]
    fn tokens() {
        assert_eq!(current_token("iron @mi"), "@mi");
        assert_eq!(current_token("a|b"), "b");
        assert_eq!(current_token("a "), "");
        assert!(has_term_before("iron "));
        assert!(!has_term_before("-"));
    }

    #[test]
    fn prefixes_after_a_space_and_the_or_operator() {
        let c = candidates("iron ", &pre(), &mods, &[]);
        let ins: Vec<&str> = c.iter().map(|c| c.insertion.as_str()).collect();
        assert_eq!(ins, ["@", "#", "$", "-", "|"]);
    }

    #[test]
    fn values_after_a_prefix() {
        let c = candidates("@mi", &pre(), &mods, &[]);
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].insertion, "@minecraft");
        assert_eq!(accept("iron @mi", &c[0]), "iron @minecraft ");
        let c = candidates("-#minecraft:p", &pre(), &mods, &[]);
        assert_eq!(accept("-#minecraft:p", &c[0]), "-#minecraft:planks ");
    }

    #[test]
    fn names_without_a_prefix() {
        let names = vec!["diamond".to_string(), "diamond sword".to_string(), "dirt".to_string()];
        let c = candidates("dia", &pre(), &mods, &names);
        let ins: Vec<&str> = c.iter().map(|c| c.insertion.as_str()).collect();
        assert_eq!(ins, ["diamond", "\"diamond sword\""]);
        assert_eq!(accept("dia", &c[1]), "\"diamond sword\" ");
    }

    #[test]
    fn nothing_for_empty_text() {
        assert!(candidates("  ", &pre(), &mods, &[]).is_empty());
    }
}
