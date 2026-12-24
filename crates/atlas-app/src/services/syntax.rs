//! Fast, wrap-safe multi-language syntax tokenizer for File Search code previews.
//! Tracks multi-line block comments across lines so wrapping never breaks highlighting.

use rust_glass::Color;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenKind {
    Plain,
    Keyword,
    String,
    Key,
    Number,
    Comment,
    TypeName,
    Punct,
}

impl TokenKind {
    pub fn color(self, dark: bool) -> Color {
        if dark {
            match self {
                Self::Plain => Color::rgba(0.92, 0.92, 0.94, 0.92),
                Self::Keyword => Color::hex(0xC084FC),  // soft violet
                Self::String => Color::hex(0x6EE7B7),   // emerald mint
                Self::Key => Color::hex(0x7DD3FC),      // sky blue
                Self::Number => Color::hex(0xFDBA74),   // warm amber
                Self::Comment => Color::hex(0x71717A),  // muted zinc
                Self::TypeName => Color::hex(0x93C5FD), // cool blue
                Self::Punct => Color::rgba(0.68, 0.68, 0.72, 0.85),
            }
        } else {
            match self {
                Self::Plain => Color::rgba(0.10, 0.10, 0.12, 0.92),
                Self::Keyword => Color::hex(0x7E22CE),
                Self::String => Color::hex(0x047857),
                Self::Key => Color::hex(0x0369A1),
                Self::Number => Color::hex(0xC2410C),
                Self::Comment => Color::hex(0x71717A),
                Self::TypeName => Color::hex(0x1D4ED8),
                Self::Punct => Color::rgba(0.38, 0.38, 0.42, 0.88),
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct Span {
    pub text: String,
    pub kind: TokenKind,
}

#[derive(Clone, Debug)]
pub struct HighlightedLine {
    pub spans: Vec<Span>,
}

/// Tokenizes and soft-wraps `source` into visual lines (at most `max_cols` chars per line,
/// `max_lines` visual lines) while keeping syntax colors intact across wrapped continuations.
pub fn highlight_code(
    source: &str,
    ext: &str,
    max_cols: usize,
    max_lines: usize,
) -> Vec<HighlightedLine> {
    let is_json = ext == "json";
    let is_hash_comment = matches!(
        ext,
        "py" | "sh" | "bash" | "zsh" | "ps1" | "yaml" | "yml" | "toml" | "ini" | "cfg" | "conf"
            | "env" | "gitignore" | "rb" | "dockerfile" | "makefile"
    );
    let is_md = matches!(ext, "md" | "markdown");
    let mut in_block_comment = false;
    let mut visual_lines: Vec<HighlightedLine> = Vec::new();

    for raw_line in source.lines() {
        if visual_lines.len() >= max_lines {
            break;
        }
        let expanded = raw_line.replace('\t', "  ");
        let spans = tokenize_line(
            &expanded,
            is_json,
            is_hash_comment,
            is_md,
            &mut in_block_comment,
        );
        // Soft-wrap spans into chunks of <= max_cols while preserving exact TokenKind!
        let mut cur: Vec<Span> = Vec::new();
        let mut col = 0usize;
        for sp in spans {
            let mut rest = sp.text.as_str();
            while !rest.is_empty() {
                let avail = max_cols.saturating_sub(col);
                if avail == 0 {
                    visual_lines.push(HighlightedLine { spans: std::mem::take(&mut cur) });
                    col = 0;
                    if visual_lines.len() >= max_lines {
                        return visual_lines;
                    }
                    continue;
                }
                let take_chars = rest.chars().count().min(avail);
                let byte_end = rest
                    .char_indices()
                    .nth(take_chars)
                    .map(|(i, _)| i)
                    .unwrap_or(rest.len());
                cur.push(Span {
                    text: rest[..byte_end].to_string(),
                    kind: sp.kind,
                });
                col += take_chars;
                rest = &rest[byte_end..];
                if !rest.is_empty() {
                    visual_lines.push(HighlightedLine { spans: std::mem::take(&mut cur) });
                    col = 0;
                    if visual_lines.len() >= max_lines {
                        return visual_lines;
                    }
                }
            }
        }
        visual_lines.push(HighlightedLine { spans: cur });
    }
    visual_lines
}

fn tokenize_line(
    line: &str,
    is_json: bool,
    is_hash_comment: bool,
    is_md: bool,
    in_block_comment: &mut bool,
) -> Vec<Span> {
    if line.is_empty() {
        return Vec::new();
    }
    if is_md {
        let trimmed = line.trim_start();
        if trimmed.starts_with('#') {
            return vec![Span { text: line.to_string(), kind: TokenKind::Keyword }];
        }
        if trimmed.starts_with("```") {
            return vec![Span { text: line.to_string(), kind: TokenKind::Comment }];
        }
    }

    let chars: Vec<char> = line.chars().collect();
    let n = chars.len();
    let mut i = 0;
    let mut out: Vec<Span> = Vec::new();

    while i < n {
        if *in_block_comment {
            let start = i;
            while i < n {
                if i + 1 < n && chars[i] == '*' && chars[i + 1] == '/' {
                    i += 2;
                    *in_block_comment = false;
                    break;
                }
                i += 1;
            }
            push_span(&mut out, &chars[start..i], TokenKind::Comment);
            continue;
        }

        let ch = chars[i];

        // Line comments: // or -- or #
        if (ch == '/' && i + 1 < n && chars[i + 1] == '/')
            || (ch == '-' && i + 1 < n && chars[i + 1] == '-')
            || (is_hash_comment && ch == '#')
        {
            push_span(&mut out, &chars[i..n], TokenKind::Comment);
            break;
        }

        // Block comment start /*
        if ch == '/' && i + 1 < n && chars[i + 1] == '*' {
            let start = i;
            i += 2;
            *in_block_comment = true;
            while i < n {
                if i + 1 < n && chars[i] == '*' && chars[i + 1] == '/' {
                    i += 2;
                    *in_block_comment = false;
                    break;
                }
                i += 1;
            }
            push_span(&mut out, &chars[start..i], TokenKind::Comment);
            continue;
        }

        // String literal (", ', `)
        if ch == '"' || ch == '\'' || ch == '`' {
            let quote = ch;
            let start = i;
            i += 1;
            while i < n {
                if chars[i] == '\\' && i + 1 < n {
                    i += 2;
                    continue;
                }
                if chars[i] == quote {
                    i += 1;
                    break;
                }
                i += 1;
            }
            // In JSON or JS objects, a quoted string followed by ':' is a Key
            let mut look = i;
            while look < n && chars[look].is_whitespace() {
                look += 1;
            }
            let kind = if (is_json || quote == '"') && look < n && chars[look] == ':' {
                TokenKind::Key
            } else {
                TokenKind::String
            };
            push_span(&mut out, &chars[start..i], kind);
            continue;
        }

        // Numbers
        if ch.is_ascii_digit() {
            let start = i;
            i += 1;
            while i < n
                && (chars[i].is_ascii_alphanumeric() || chars[i] == '.' || chars[i] == '_')
            {
                i += 1;
            }
            push_span(&mut out, &chars[start..i], TokenKind::Number);
            continue;
        }

        // Identifiers / keywords / types
        if ch.is_ascii_alphabetic() || ch == '_' || ch == '@' {
            let start = i;
            i += 1;
            while i < n && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            let word: String = chars[start..i].iter().collect();
            let mut look = i;
            while look < n && chars[look].is_whitespace() {
                look += 1;
            }
            let kind = if is_keyword(&word) {
                TokenKind::Keyword
            } else if matches!(word.as_str(), "true" | "false" | "null" | "None" | "Some" | "Ok" | "Err" | "nil" | "self" | "Self") {
                TokenKind::Number
            } else if look < n && chars[look] == ':' && !word.starts_with('@') {
                TokenKind::Key
            } else if ch.is_ascii_uppercase() {
                TokenKind::TypeName
            } else {
                TokenKind::Plain
            };
            push_span(&mut out, &chars[start..i], kind);
            continue;
        }

        // Whitespace
        if ch.is_whitespace() {
            let start = i;
            while i < n && chars[i].is_whitespace() {
                i += 1;
            }
            push_span(&mut out, &chars[start..i], TokenKind::Plain);
            continue;
        }

        // Punctuation / operators
        push_span(&mut out, &chars[i..i + 1], TokenKind::Punct);
        i += 1;
    }
    out
}

fn push_span(out: &mut Vec<Span>, slice: &[char], kind: TokenKind) {
    let text: String = slice.iter().collect();
    if let Some(last) = out.last_mut()
        && last.kind == kind
    {
        last.text.push_str(&text);
        return;
    }
    out.push(Span { text, kind });
}

fn is_keyword(w: &str) -> bool {
    matches!(
        w,
        "fn" | "let" | "mut" | "const" | "pub" | "struct" | "enum" | "impl" | "trait" | "use"
            | "mod" | "match" | "if" | "else" | "for" | "while" | "loop" | "return" | "async"
            | "await" | "where" | "type" | "in" | "as" | "break" | "continue" | "unsafe"
            | "import" | "export" | "from" | "default" | "function" | "class" | "interface"
            | "extends" | "new" | "var" | "def" | "elif" | "pass" | "with" | "try" | "except"
            | "finally" | "raise" | "lambda" | "func" | "private" | "public" | "internal"
            | "static" | "final" | "guard" | "switch" | "case" | "protocol" | "extension"
            | "nonisolated" | "package" | "select" | "defer" | "go" | "chan" | "void" | "int"
            | "float" | "double" | "bool" | "char" | "auto" | "template" | "namespace"
            | "SELECT" | "FROM" | "WHERE" | "INSERT" | "UPDATE" | "DELETE" | "CREATE" | "TABLE"
    )
}
