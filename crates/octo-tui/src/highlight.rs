//! Syntax tokens for the code in a patch.

use std::ops::Range;
use std::path::Path;
use std::sync::LazyLock;

use syntect::parsing::{ParseState, ScopeStack, SyntaxReference, SyntaxSet};

use crate::review::{Parsed, RowKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Token {
    Keyword,
    String,
    Comment,
    Number,
    Type,
    Function,
}

/// One entry per patch line: byte ranges into the code after the sign.
pub type Tokens = Vec<Vec<(Range<usize>, Token)>>;

/// Files with more patch rows than this are left unhighlighted.
const MAX_ROWS: usize = 5000;

static SYNTAXES: LazyLock<SyntaxSet> = LazyLock::new(SyntaxSet::load_defaults_newlines);

fn syntax_for(path: &str) -> Option<&'static SyntaxReference> {
    let path = Path::new(path);
    let by = |s: Option<&std::ffi::OsStr>| SYNTAXES.find_syntax_by_extension(s?.to_str()?);
    by(path.extension()).or_else(|| by(path.file_name()))
}

fn kind(stack: &ScopeStack) -> Option<Token> {
    // The innermost scope that means something wins, except that everything
    // inside a comment or a string belongs to it.
    let mut found = None;
    for scope in stack.as_slice() {
        let name = scope.build_string();
        let is = |prefix: &str| {
            name.strip_prefix(prefix)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
        };
        if is("comment") {
            return Some(Token::Comment);
        }
        if is("string") {
            return Some(Token::String);
        }
        let token = if is("constant.numeric") {
            Token::Number
        } else if is("entity.name.function") || is("support.function") {
            Token::Function
        } else if is("entity.name.type")
            || is("entity.name.class")
            || is("entity.name.struct")
            || is("entity.name.enum")
            || is("support.type")
            || is("support.class")
            || is("storage.type.numeric")
            || is("storage.type.primitive")
        {
            Token::Type
        } else if is("keyword.operator") {
            continue;
        } else if is("keyword") || is("storage") {
            Token::Keyword
        } else {
            continue;
        };
        found = Some(token);
    }
    found
}

/// One side of a hunk: the file as it was, or as it is now.
struct Stream {
    state: ParseState,
    stack: ScopeStack,
    broken: bool,
}

impl Stream {
    fn new(syntax: &SyntaxReference) -> Stream {
        Stream {
            state: ParseState::new(syntax),
            stack: ScopeStack::new(),
            broken: false,
        }
    }

    fn line(&mut self, code: &str) -> Vec<(Range<usize>, Token)> {
        let mut out: Vec<(Range<usize>, Token)> = Vec::new();
        if self.broken {
            return out;
        }
        let text = format!("{code}\n");
        let Ok(ops) = self.state.parse_line(&text, &SYNTAXES) else {
            self.broken = true;
            return out;
        };
        let mut start = 0;
        let end = [(text.len(), None)];
        let ops = ops.iter().map(|(at, op)| (*at, Some(op))).chain(end);
        for (at, op) in ops {
            let to = at.min(code.len());
            if to > start {
                if let Some(token) = kind(&self.stack) {
                    match out.last_mut() {
                        Some((last, t)) if *t == token && last.end == start => last.end = to,
                        _ => out.push((start..to, token)),
                    }
                }
                start = to;
            }
            if let Some(op) = op
                && self.stack.apply(op).is_err()
            {
                self.broken = true;
                break;
            }
        }
        out
    }
}

pub fn highlight(parsed: &Parsed, lines: &[String]) -> Tokens {
    let mut tokens: Tokens = vec![Vec::new(); lines.len()];
    let mut sizes = vec![0usize; parsed.files.len()];
    for row in &parsed.rows {
        if let Some(size) = row.file.and_then(|f| sizes.get_mut(f)) {
            *size += 1;
        }
    }
    let mut file = None;
    let mut syntax = None;
    let mut sides: Option<(Stream, Stream)> = None;
    for ((row, line), out) in parsed.rows.iter().zip(lines).zip(&mut tokens) {
        if row.file != file {
            file = row.file;
            sides = None;
            syntax = file
                .filter(|&f| sizes.get(f).is_some_and(|&n| n <= MAX_ROWS))
                .and_then(|f| syntax_for(&parsed.files.get(f)?.path));
        }
        match row.kind {
            RowKind::Meta => sides = None,
            RowKind::Hunk => sides = syntax.map(|s| (Stream::new(s), Stream::new(s))),
            kind => {
                let (Some((old, new)), Some(code)) = (&mut sides, line.get(1..)) else {
                    continue;
                };
                if line.starts_with('\\') {
                    continue;
                }
                match kind {
                    RowKind::Removed => *out = old.line(code),
                    RowKind::Added => *out = new.line(code),
                    _ => {
                        old.line(code);
                        *out = new.line(code);
                    }
                }
            }
        }
    }
    tokens
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::review;

    fn run(path: &str, body: &[&str]) -> (Vec<String>, Tokens) {
        let mut lines = vec![
            format!("diff --git a/{path} b/{path}"),
            format!("--- a/{path}"),
            format!("+++ b/{path}"),
        ];
        lines.extend(body.iter().map(|l| l.to_string()));
        let tokens = highlight(&review::parse(&lines), &lines);
        (lines, tokens)
    }

    fn has(lines: &[String], tokens: &Tokens, row: usize, text: &str, token: Token) -> bool {
        tokens[row]
            .iter()
            .any(|(r, t)| *t == token && lines[row][1..][r.clone()].contains(text))
    }

    #[test]
    fn keyword_string_and_comment() {
        let (l, t) = run(
            "a.rs",
            &["@@ -0,0 +1,3 @@", "+let a =", "+\"text\";", "+// note"],
        );
        assert!(has(&l, &t, 4, "let", Token::Keyword));
        assert!(has(&l, &t, 5, "text", Token::String));
        assert!(has(&l, &t, 6, "note", Token::Comment));
    }

    #[test]
    fn removed_comment_does_not_leak_into_added_side() {
        let (l, t) = run(
            "a.rs",
            &["@@ -1,2 +1,1 @@", "-/*", "-inside", "+let a = 1;"],
        );
        assert!(has(&l, &t, 5, "inside", Token::Comment));
        assert!(has(&l, &t, 6, "let", Token::Keyword));
        assert!(!t[6].iter().any(|(_, k)| *k == Token::Comment));
    }

    #[test]
    fn state_resets_at_a_hunk_header() {
        let (l, t) = run(
            "a.rs",
            &["@@ -0,0 +1 @@", "+/*", "@@ -0,0 +9 @@", "+let a = 1;"],
        );
        assert!(has(&l, &t, 6, "let", Token::Keyword));
    }

    #[test]
    fn unknown_extension_gives_empty_vectors() {
        let (_, t) = run("a.zzznope", &["@@ -0,0 +1 @@", "+let a = 1;"]);
        assert!(t.iter().all(Vec::is_empty));
    }

    #[test]
    fn one_entry_per_line() {
        let (l, t) = run("a.rs", &["@@ -1 +1 @@", "-let a = 1;", "+let a = 2;"]);
        assert_eq!(t.len(), l.len());
        assert!(t[..4].iter().all(Vec::is_empty));
    }
}
