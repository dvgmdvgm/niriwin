//! **Code on the shelf**: a scoring heuristic that says whether a text is clearly code, and a
//! generic tokenizer (no per-language grammar) that splits a preview into colouring spans.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Token {
    Keyword,
    Str,
    Number,
    Comment,
    Punctuation,
    Plain,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeSpan {
    pub kind: Token,
    pub text: String,
}

const KEYWORDS: &[&str] = &[
    "fn", "function", "def", "class", "import", "from", "const", "let", "var", "return", "if", "else", "for",
    "while", "public", "private", "static", "struct", "enum", "impl", "interface", "type", "use", "pub", "mod",
    "match", "async", "await", "new", "package", "namespace", "int", "void", "true", "false", "null", "None",
    "self", "this", "in", "try", "catch", "throw", "switch", "case",
];

/// Splits `s` into spans; adjacent spans of one kind are joined, so the texts concatenate to `s`.
pub fn tokenize(s: &str) -> Vec<CodeSpan> {
    let cs: Vec<char> = s.chars().collect();
    let mut out: Vec<CodeSpan> = Vec::new();
    let mut push = |kind, text: String| match out.last_mut() {
        Some(l) if l.kind == kind => l.text.push_str(&text),
        _ => out.push(CodeSpan { kind, text }),
    };
    let at_line_start = |i: usize| cs[..i].iter().rev().take_while(|c| **c != '\n').all(|c| c.is_whitespace());
    let mut i = 0;
    while i < cs.len() {
        let c = cs[i];
        let mut j = i + 1;
        let kind = if (c == '/' && cs.get(i + 1) == Some(&'/'))
            || (c == '#' && at_line_start(i) && cs.get(i + 1).is_none_or(|n| n.is_whitespace()))
        {
            while j < cs.len() && cs[j] != '\n' {
                j += 1;
            }
            Token::Comment
        } else if c == '"' || c == '\'' || c == '`' {
            // an unclosed quote ends at the line's end (an apostrophe in prose)
            while j < cs.len() && cs[j] != '\n' && cs[j] != c {
                j += if cs[j] == '\\' { 2 } else { 1 };
            }
            j = (j + 1).min(cs.len());
            Token::Str
        } else if c.is_ascii_digit() {
            while j < cs.len() && (cs[j].is_alphanumeric() || cs[j] == '.' || cs[j] == '_') {
                j += 1;
            }
            Token::Number
        } else if c.is_alphabetic() || c == '_' {
            while j < cs.len() && (cs[j].is_alphanumeric() || cs[j] == '_') {
                j += 1;
            }
            if KEYWORDS.contains(&cs[i..j].iter().collect::<String>().as_str()) { Token::Keyword } else { Token::Plain }
        } else if c.is_ascii_punctuation() {
            Token::Punctuation
        } else {
            Token::Plain
        };
        let j = j.min(cs.len());
        push(kind, cs[i..j].iter().collect());
        i = j;
    }
    out
}

/// Whether the text is clearly code. Any doubt is `false`; a one-liner needs strong signals.
pub fn looks_like_code(text: &str) -> bool {
    let t = text.trim();
    let lines: Vec<&str> = t.lines().map(str::trim_end).filter(|l| !l.trim().is_empty()).collect();
    if lines.is_empty() {
        return false;
    }
    let mut score = 0i32;
    let opens = t.matches(['(', '[', '{']).count();
    if opens + t.matches([')', ']', '}']).count() > 0 {
        let depth = t.chars().try_fold(0i32, |d, c| {
            let d = d + match c { '(' | '[' | '{' => 1, ')' | ']' | '}' => -1, _ => 0 };
            (d >= 0).then_some(d)
        });
        score += if depth == Some(0) { 1 } else { -2 };
    }
    let ends = lines.iter().filter(|l| l.ends_with([';', '{', '}'])).count();
    score += ends.min(3) as i32;
    if ["=>", "::", "!="].iter().any(|op| t.contains(op)) {
        score += 3;
    } else if ["->", "==", "&&", "||"].iter().any(|op| t.contains(op)) {
        score += 1; // common in prose too; needs company
    }
    if lines.len() > 1 && lines.iter().skip(1).any(|l| l.starts_with("  ") || l.starts_with('\t')) {
        score += 2;
    }
    if lines.iter().any(|l| l.contains(" = ") || l.contains(":=")) {
        score += 1;
    }
    let symbolic = |l: &str| l.contains(['{', '}', '(', ')', '[', ']', '=', ';', ':', '<', '>']);
    let kw = lines
        .iter()
        .filter(|l| {
            let first = l.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '#')).next().unwrap_or("");
            (KEYWORDS.contains(&first) || first == "#include") && l.len() > first.len() && symbolic(l)
        })
        .count();
    score += 2 * kw.min(2) as i32;
    // a css declaration: `name: value;`
    if lines.len() == 1 {
        if let Some((name, rest)) = t.split_once(':') {
            if rest.ends_with(';') && !name.is_empty() && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') {
                score += 3;
            }
        }
    }
    if t.ends_with(['.', '?', '!']) {
        score -= 2;
    }
    score -= lines.iter().filter(|l| l.split_whitespace().count() >= 6 && !symbolic(l)).count().min(3) as i32;
    score >= if lines.len() > 1 { 4 } else { 3 }
}
