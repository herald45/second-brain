//! Journal parsing: split Markdown into stable, hashable blocks (paragraphs and
//! lists). Blocks are the unit the model reads; nothing in a note is a command.

use crate::util::{normalize, sha256_hex};
use chrono::NaiveDate;

#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    /// 1-based line where the block starts.
    pub line: usize,
    pub section: Option<String>,
    pub text: String,
    pub hash: String,
}

#[derive(Debug, Clone, Default)]
pub struct Parsed {
    pub date: Option<NaiveDate>,
    pub blocks: Vec<Block>,
}

/// Parse a journal file. `file_stem` is used for the entry date when the
/// frontmatter has no `date:`.
pub fn parse(content: &str, file_stem: &str) -> Parsed {
    let mut parsed = Parsed { date: crate::util::parse_date(file_stem), blocks: vec![] };
    let lines: Vec<&str> = content.lines().collect();
    let mut i = 0;

    // Frontmatter
    if lines.first().map(|l| l.trim()) == Some("---")
        && let Some(end) = lines.iter().skip(1).position(|l| l.trim() == "---")
    {
        for l in &lines[1..=end] {
            if let Some(v) = l.trim().strip_prefix("date:")
                && let Some(d) = crate::util::parse_date(v.trim().trim_matches('"'))
            {
                parsed.date = Some(d);
            }
        }
        i = end + 2;
    }

    let mut section: Option<String> = None;
    let mut cur: Option<(usize, Vec<String>, usize)> = None; // (line, lines, list indent or usize::MAX for paragraph)
    let mut in_fence = false;

    let flush = |cur: &mut Option<(usize, Vec<String>, usize)>, out: &mut Vec<Block>, section: &Option<String>| {
        if let Some((line, ls, _)) = cur.take() {
            let text = ls.join("\n").trim().to_string();
            if !text.is_empty() {
                out.push(Block { line, section: section.clone(), hash: block_hash(&text), text });
            }
        }
    };

    while i < lines.len() {
        let raw = lines[i];
        let t = raw.trim();
        let lineno = i + 1;
        i += 1;
        if t.starts_with("```") || t.starts_with("~~~") {
            flush(&mut cur, &mut parsed.blocks, &section);
            in_fence = !in_fence;
            continue;
        }
        if in_fence || t.starts_with("<!--") {
            continue;
        }
        if t.is_empty() {
            flush(&mut cur, &mut parsed.blocks, &section);
            continue;
        }
        if let Some(h) = heading(t) {
            flush(&mut cur, &mut parsed.blocks, &section);
            section = Some(h.to_string());
            continue;
        }
        let indent = raw.len() - raw.trim_start().len();
        if is_list_item(t) {
            flush(&mut cur, &mut parsed.blocks, &section);
            cur = Some((lineno, vec![t.to_string()], indent));
            continue;
        }
        match &mut cur {
            // continuation of a list item (indented) or of a paragraph
            Some((_, ls, ind)) if *ind == usize::MAX || indent > *ind => ls.push(t.to_string()),
            _ => {
                flush(&mut cur, &mut parsed.blocks, &section);
                cur = Some((lineno, vec![t.to_string()], usize::MAX));
            }
        }
    }
    flush(&mut cur, &mut parsed.blocks, &section);
    parsed.blocks = group_lists(std::mem::take(&mut parsed.blocks));
    parsed
}

/// Leading ordinal of a list item: `1.`, `2)`, `3.Text`, `4️⃣`. Not `1.5h`.
fn ordinal(text: &str) -> Option<u32> {
    let t = text.trim_start();
    let digits: String = t.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() || digits.len() > 3 {
        return None;
    }
    let rest = &t[digits.len()..];
    let ok = if let Some(r) = rest.strip_prefix('.').or_else(|| rest.strip_prefix(')')) {
        !r.starts_with(|c: char| c.is_ascii_digit())
    } else {
        rest.starts_with('\u{FE0F}') || rest.starts_with('\u{20E3}')
    };
    if ok { digits.parse().ok() } else { None }
}

fn last_ordinal(text: &str) -> Option<u32> {
    text.lines().filter_map(ordinal).next_back()
}

fn is_bullet(text: &str) -> bool {
    let t = text.trim_start();
    (t.starts_with("- ") || t.starts_with("* ") || t.starts_with("+ ")) && !is_checkbox(t)
}

fn is_checkbox(text: &str) -> bool {
    let t = strip_marker(text).to_lowercase();
    t.starts_with("[ ]") || t.starts_with("[x]") || t.starts_with("[-]")
}

const MAX_GROUP_CHARS: usize = 4000;

/// Merge list items into one semantic block so a list ("7 date ideas") is
/// understood as a whole: numbering that continues across blank lines,
/// adjacent bullets, and an intro line ending with ':' before a list.
/// Checkboxes stay separate (each is a task).
fn group_lists(blocks: Vec<Block>) -> Vec<Block> {
    let mut out: Vec<Block> = vec![];
    for b in blocks {
        let merge = match out.last() {
            Some(prev)
                if !is_checkbox(&prev.text)
                    && !is_checkbox(&b.text)
                    && prev.text.len() + b.text.len() < MAX_GROUP_CHARS =>
            {
                let prev_end = prev.line + prev.text.lines().count() - 1;
                let adjacent = b.line == prev_end + 1;
                let close = b.line <= prev_end + 2;
                let continues =
                    matches!((last_ordinal(&prev.text), ordinal(&b.text)), (Some(p), Some(n)) if n == p + 1);
                let bullets =
                    adjacent && is_bullet(&b.text) && (is_bullet(&prev.text) || prev.text.trim_end().ends_with(':'));
                let intro = close
                    && prev.text.lines().count() == 1
                    && prev.text.trim_end().ends_with(':')
                    && (ordinal(&b.text) == Some(1) || is_bullet(&b.text));
                prev.section == b.section && (continues || bullets || intro)
            }
            _ => false,
        };
        if merge {
            let prev = out.last_mut().unwrap();
            let sep = if b.line == prev.line + prev.text.lines().count() { "\n" } else { "\n\n" };
            prev.text = format!("{}{sep}{}", prev.text, b.text);
            prev.hash = block_hash(&prev.text);
        } else {
            out.push(b);
        }
    }
    out
}

fn heading(t: &str) -> Option<&str> {
    let h = t.trim_start_matches('#');
    (h.len() < t.len() && t.len() - h.len() <= 6 && h.starts_with(' ')).then(|| h.trim())
}

fn is_list_item(t: &str) -> bool {
    if t.starts_with("- ") || t.starts_with("* ") || t.starts_with("+ ") {
        return true;
    }
    let digits = t.chars().take_while(|c| c.is_ascii_digit()).count();
    digits > 0 && (t[digits..].starts_with(". ") || t[digits..].starts_with(") "))
}

/// Hash of whitespace-normalized text: reflowing a paragraph is not a change.
/// Journal files made from a capture pad's free text contain this in their name.
pub const CAPTURE_MARK: &str = "-bloc-notes-";

/// True for a journal file written from the capture pad (`journal/inbox/…-bloc-notes-…`).
pub fn is_capture_note(rel: &str) -> bool {
    rel.starts_with("journal/inbox/") && rel.contains(CAPTURE_MARK)
}

pub fn block_hash(text: &str) -> String {
    sha256_hex(&text.split_whitespace().collect::<Vec<_>>().join(" "))
}

pub fn word_count(text: &str) -> usize {
    text.split_whitespace().count()
}

/// Strip list markers from a block for display/prompting.
pub fn strip_marker(text: &str) -> &str {
    let t = text.trim_start();
    for m in ["- ", "* ", "+ "] {
        if let Some(r) = t.strip_prefix(m) {
            return r;
        }
    }
    t
}

pub fn normalized_title(t: &str) -> String {
    normalize(t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_blocks() {
        let md = "---\ndate: 2026-11-06\n---\n# Day\n\nFirst para\ncontinues here.\n\n- [ ] task one\n  more detail\n- item two\n\n```\ncode - [ ] ignored\n```\nLast.";
        let p = parse(md, "whatever");
        assert_eq!(p.date, NaiveDate::from_ymd_opt(2026, 11, 6));
        let texts: Vec<_> = p.blocks.iter().map(|b| b.text.as_str()).collect();
        assert_eq!(texts, vec!["First para\ncontinues here.", "- [ ] task one\nmore detail", "- item two", "Last."]);
        assert_eq!(p.blocks[0].line, 6);
        assert_eq!(p.blocks[0].section.as_deref(), Some("Day"));
    }

    #[test]
    fn malformed_markdown_does_not_panic() {
        for md in ["---\nunterminated", "```\nnever closed", "# \n#\n- \n-", "\u{0}\u{feff}[[ [[]] ]]", ""] {
            let _ = parse(md, "2026-01-01");
        }
    }

    #[test]
    fn groups_lists_into_one_block() {
        let md = "Here are the top 3 advice:\n\n1)First one\n\n2)Second one\n\n3)Third\n\nAfter.\n\n\
1. The Real Date:\n   ask questions\n\n2. The Grocery Date:\n   budget\n\n\
- Read the kernel\n- Rewrite Git\n- Build a GC\n\n\
1.SSH lab\nTech: Kali\n\n2.Port scan lab\nTech: Nmap\n\n\
- [ ] task a\n- [ ] task b\n\nTook 1.5h today.\n\n2. not a continuation";
        let p = parse(md, "2026-11-07");
        let t: Vec<&str> = p.blocks.iter().map(|b| b.text.as_str()).collect();
        assert_eq!(t.len(), 9, "{t:#?}");
        assert!(t[0].starts_with("Here are") && t[0].ends_with("3)Third"));
        assert_eq!(t[1], "After.");
        assert!(t[2].contains("Real Date") && t[2].contains("Grocery Date"));
        assert!(t[3].contains("kernel") && t[3].contains("GC"));
        assert!(t[4].contains("SSH lab") && t[4].contains("Port scan lab"));
        assert_eq!((t[5], t[6]), ("- [ ] task a", "- [ ] task b"));
        assert_eq!(t[7], "Took 1.5h today.");
        assert_eq!(t[8], "2. not a continuation");
        assert_eq!(ordinal("4\u{FE0F}\u{20E3} Reddit"), Some(4));
        assert_eq!(ordinal("1.5h of work"), None);
    }

    #[test]
    fn hash_ignores_reflow() {
        assert_eq!(block_hash("a  b\nc"), block_hash("a b c"));
    }
}
