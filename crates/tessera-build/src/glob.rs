//! Minimal path glob matcher with literal `/` separators.

use anyhow::{Result, bail};

#[derive(Debug, Clone)]
enum Token {
    Literal(char),
    AnyChar,
    Star,
    DoubleStar,
    CharClass {
        negated: bool,
        ranges: Vec<(char, char)>,
    },
}

#[derive(Debug, Clone)]
struct CompiledGlob(Vec<Token>);

/// Compiled set of asset glob patterns.
#[derive(Debug, Clone, Default)]
pub(crate) struct GlobMatcher(Vec<CompiledGlob>);

impl GlobMatcher {
    /// Compiles slash-separated glob patterns supporting `*`, `**`, `?`, and `[...]`.
    pub(crate) fn compile(patterns: &[String], key: &str) -> Result<Self> {
        let mut compiled = Vec::with_capacity(patterns.len());
        for pattern in patterns {
            let normalized = pattern.trim().replace('\\', "/");
            let normalized = normalized.strip_prefix("./").unwrap_or(&normalized);
            if normalized.is_empty() {
                bail!("Empty pattern in `assets.{key}`");
            }
            compiled.push(compile_one(normalized, pattern, key)?);
        }
        Ok(Self(compiled))
    }

    /// Returns `true` if `path` matches any pattern in this set.
    pub(crate) fn is_match(&self, path: &str) -> bool {
        let chars: Vec<char> = path.chars().collect();
        self.0.iter().any(|glob| matches(&glob.0, &chars))
    }
}

fn compile_one(pattern: &str, original: &str, key: &str) -> Result<CompiledGlob> {
    let chars: Vec<char> = pattern.chars().collect();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '*' => {
                if i + 1 < chars.len() && chars[i + 1] == '*' {
                    while i + 1 < chars.len() && chars[i + 1] == '*' {
                        i += 1;
                    }
                    tokens.push(Token::DoubleStar);
                } else {
                    tokens.push(Token::Star);
                }
                i += 1;
            }
            '?' => {
                tokens.push(Token::AnyChar);
                i += 1;
            }
            '[' => {
                i += 1;
                if i >= chars.len() {
                    bail!("Unclosed character class in pattern `{original}` for `assets.{key}`");
                }
                let negated = if matches!(chars[i], '!' | '^') {
                    i += 1;
                    true
                } else {
                    false
                };
                let mut ranges = Vec::new();
                let mut closed = false;
                while i < chars.len() {
                    let ch = chars[i];
                    if ch == ']' && !ranges.is_empty() {
                        closed = true;
                        i += 1;
                        break;
                    }
                    if i + 2 < chars.len() && chars[i + 1] == '-' && chars[i + 2] != ']' {
                        let end = chars[i + 2];
                        if ch > end {
                            bail!(
                                "Invalid character range in pattern `{original}` for `assets.{key}`"
                            );
                        }
                        ranges.push((ch, end));
                        i += 3;
                    } else {
                        ranges.push((ch, ch));
                        i += 1;
                    }
                }
                if !closed {
                    bail!("Unclosed character class in pattern `{original}` for `assets.{key}`");
                }
                tokens.push(Token::CharClass { negated, ranges });
            }
            ch => {
                tokens.push(Token::Literal(ch));
                i += 1;
            }
        }
    }
    Ok(CompiledGlob(tokens))
}

fn matches(tokens: &[Token], text: &[char]) -> bool {
    let mut ti = 0usize;
    let mut si = 0usize;
    let mut star_ti: Option<usize> = None;
    let mut star_si = 0usize;
    let mut star_crosses_slash = false;

    while si < text.len() {
        if let Some(token) = tokens.get(ti) {
            match token {
                Token::Literal(ch) if *ch == text[si] => {
                    ti += 1;
                    si += 1;
                    continue;
                }
                Token::AnyChar if text[si] != '/' => {
                    ti += 1;
                    si += 1;
                    continue;
                }
                Token::CharClass { negated, ranges } if text[si] != '/' => {
                    let in_class = ranges.iter().any(|&(a, b)| (a..=b).contains(&text[si]));
                    if in_class != *negated {
                        ti += 1;
                        si += 1;
                        continue;
                    }
                }
                Token::Star => {
                    star_ti = Some(ti);
                    star_si = si;
                    star_crosses_slash = false;
                    ti += 1;
                    continue;
                }
                Token::DoubleStar => {
                    star_ti = Some(ti);
                    star_si = si;
                    star_crosses_slash = true;
                    ti += 1;
                    continue;
                }
                _ => {}
            }
        }

        if let Some(saved_ti) = star_ti
            && (star_crosses_slash || text[star_si] != '/')
        {
            star_si += 1;
            si = star_si;
            ti = saved_ti + 1;
            continue;
        }
        return false;
    }

    while matches!(tokens.get(ti), Some(Token::Star | Token::DoubleStar)) {
        ti += 1;
    }
    ti == tokens.len()
}

#[cfg(test)]
mod tests {
    use super::GlobMatcher;

    #[test]
    fn matches_literal_separator_globs() {
        let matcher = GlobMatcher::compile(
            &[
                "fonts/*.ttf".into(),
                "./licenses/**".into(),
                "icons/ic_[a-z]?.svg".into(),
            ],
            "embed",
        )
        .expect("valid globs");

        assert!(matcher.is_match("fonts/a.ttf"));
        assert!(!matcher.is_match("fonts/nested/b.ttf"));
        assert!(matcher.is_match("licenses/x/OFL.txt"));
        assert!(matcher.is_match("licenses/NOTICE"));
        assert!(matcher.is_match("icons/ic_a1.svg"));
        assert!(!matcher.is_match("icons/ic_11.svg"));
        assert!(!matcher.is_match("icons/ic_a/1.svg"));
    }

    #[test]
    fn rejects_empty_and_malformed_patterns() {
        assert!(GlobMatcher::compile(&["  ".into()], "embed").is_err());
        assert!(GlobMatcher::compile(&["[abc".into()], "embed").is_err());
        assert!(GlobMatcher::compile(&["[z-a]".into()], "embed").is_err());
    }
}
