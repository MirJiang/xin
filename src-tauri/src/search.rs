//! Files-first full-text search: **no inverted index**.
//!
//! Pages are read from their `.md` files on each
//! query; external text files are scanned through the `ext_text` cache in SQLite. The
//! files (and the row metadata in SQLite) stay the only source of truth, so there is
//! nothing to rebuild, no writer lock between GUI and MCP, and no stale reader.
//!
//! Why scanning: a personal corpus is small (10^4 notes × a few KB) and Chinese has no
//! word delimiters — substring matching handles 1/2/3-character queries natively, where
//! an n-gram index needs a `min_gram` workaround and a separate lifecycle. See
//! `docs/搜索重构-验证报告.md` for the benchmark and the switch-over conditions.
//!
//! Ranking is deliberately simple and predictable:
//!   title == query 100 · title starts with query 60 · title contains all terms 40 ·
//!   title contains some term 20 · body occurrences (capped) × 2, then recency.
use serde::Serialize;

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub id: i64,
    /// `page` | `ext`
    pub kind: String,
    pub title: String,
    pub snippet: String,
    /// 文本文件正文命中所在的 1 基行号；页面标题/正文命中为 null。
    pub line: Option<i64>,
}

/// A query split on whitespace and case-folded. Every term must appear in the title or
/// the body (AND semantics); a Chinese query without spaces is a single term.
#[derive(Debug, Clone, Default)]
pub struct Query {
    pub terms: Vec<String>,
}

impl Query {
    pub fn is_empty(&self) -> bool {
        self.terms.is_empty()
    }
}

pub fn parse_query(raw: &str) -> Query {
    Query {
        terms: raw
            .split_whitespace()
            .map(|t| t.to_lowercase())
            .filter(|t| !t.is_empty())
            .collect(),
    }
}

/// Score one document. `None` means at least one term is missing (no hit).
pub fn evaluate(title: &str, body: &str, q: &Query) -> Option<(f64, String)> {
    if q.is_empty() {
        return None;
    }
    let title_lc = title.to_lowercase();
    let body_lc = body.to_lowercase();
    let mut title_hits = 0usize;
    let mut body_count = 0usize;
    for term in &q.terms {
        let in_title = title_lc.contains(term.as_str());
        let count = body_lc.matches(term.as_str()).count();
        if !in_title && count == 0 {
            return None;
        }
        if in_title {
            title_hits += 1;
        }
        body_count += count.min(20);
    }

    let joined = q.terms.join(" ");
    let mut score = 0.0;
    if title_lc.trim() == joined {
        score += 100.0;
    } else if title_lc.starts_with(&q.terms[0]) {
        score += 60.0;
    } else if title_hits == q.terms.len() {
        score += 40.0;
    } else if title_hits > 0 {
        score += 20.0;
    }
    score += body_count as f64 * 2.0;

    let snippet = q
        .terms
        .iter()
        .find_map(|t| snippet_for(body, &body_lc, t))
        .unwrap_or_default();
    Some((score, snippet))
}

/// How long a snippet may get, in characters.
const SNIPPET_CHARS: usize = 200;

fn snippet_for(body: &str, body_lc: &str, term: &str) -> Option<String> {
    let lower_pos = body_lc.find(term)?;
    let pos = source_index(body, lower_pos)?;
    let start = body[..pos]
        .rfind('\n')
        .map(|i| i + 1)
        .unwrap_or_else(|| floor_char(body, pos.saturating_sub(40)));
    let end = body[pos..]
        .find('\n')
        .map(|i| pos + i)
        .unwrap_or_else(|| floor_char(body, (pos + 120).min(body.len())));
    if start >= end {
        return Some(String::new());
    }
    let line = body[start..end].trim();
    let mut chars = line.chars();
    let head: String = chars.by_ref().take(SNIPPET_CHARS).collect();
    if chars.next().is_some() {
        Some(format!("{head}…"))
    } else {
        Some(head)
    }
}

/// Map a byte index in `text.to_lowercase()` back to a char boundary in `text`.
///
/// `str::to_lowercase` can change byte lengths (`İ` → `i̇`), so the two strings are not
/// interchangeable. This walks the source on char boundaries and accumulates the
/// lowercase length, exactly like the snippet code in tolaria (design reference only).
fn source_index(text: &str, lower_index: usize) -> Option<usize> {
    let mut lowered = 0usize;
    for (source_index, ch) in text.char_indices() {
        if lowered >= lower_index {
            return Some(source_index);
        }
        lowered += ch.to_lowercase().map(|c| c.len_utf8()).sum::<usize>();
        if lowered > lower_index {
            return Some(source_index);
        }
    }
    if lowered >= lower_index {
        Some(text.len())
    } else {
        None
    }
}

fn floor_char(text: &str, index: usize) -> usize {
    let mut index = index.min(text.len());
    while index > 0 && !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(raw: &str) -> Query {
        parse_query(raw)
    }

    #[test]
    fn query_is_case_folded_and_split() {
        let query = q("  Foo   bar\tBAZ ");
        assert_eq!(query.terms, vec!["foo", "bar", "baz"]);
        assert!(q("   ").is_empty());
    }

    #[test]
    fn every_term_must_appear() {
        let doc = ("项目计划", "本周的项目进度与计划复盘");
        assert!(evaluate(doc.0, doc.1, &q("项目")).is_some());
        assert!(evaluate(doc.0, doc.1, &q("项目 计划")).is_some());
        assert!(evaluate(doc.0, doc.1, &q("项目 预算")).is_none());
    }

    #[test]
    fn ranking_prefers_title_matches() {
        let query = q("紫金山");
        let exact = evaluate("紫金山", "正文", &query).unwrap().0;
        let prefix = evaluate("紫金山观测记录", "正文", &query).unwrap().0;
        let contains = evaluate("夜爬紫金山", "正文", &query).unwrap().0;
        let body_only = evaluate("周末", "去了紫金山", &query).unwrap().0;
        assert!(exact > prefix, "{exact} vs {prefix}");
        assert!(prefix > contains, "{prefix} vs {contains}");
        assert!(contains > body_only, "{contains} vs {body_only}");
    }

    #[test]
    fn more_body_hits_score_higher() {
        let query = q("关键词");
        let once = evaluate("t", "关键词", &query).unwrap().0;
        let thrice = evaluate("t", "关键词 关键词 关键词", &query).unwrap().0;
        assert!(thrice > once);
    }

    #[test]
    fn snippet_for_chinese_is_bounded_to_the_line() {
        let body = "第一行\n这里有关键词紫金山天文台\n第三行";
        let (_, snippet) = evaluate("标题", body, &q("紫金山")).unwrap();
        assert!(snippet.contains("紫金山"), "{snippet}");
        assert!(!snippet.contains("第一行"), "{snippet}");
    }

    #[test]
    fn snippet_handles_multibyte_lowercase_mapping() {
        // İ lowercases to "i̇" (two code points), so lowercase offsets differ from source.
        let body = "İstanbul 的紫金山";
        let (_, snippet) = evaluate("t", body, &q("紫金山")).unwrap();
        assert!(snippet.contains("紫金山"), "{snippet}");
        assert!(snippet.is_char_boundary(0));
        assert!(snippet.is_char_boundary(snippet.len()));
    }

    #[test]
    fn snippet_is_truncated_by_chars_not_bytes() {
        // 关键词在一行很长的文本开头：片段取到行尾，再按字符截断到 200 字符。
        let body = format!("关键词{}\n尾部", "很长".repeat(200));
        let (_, snippet) = evaluate("t", &body, &q("关键词")).unwrap();
        assert!(snippet.ends_with('…'), "{snippet}");
        assert!(snippet.chars().count() <= SNIPPET_CHARS + 1);
        assert!(snippet.is_char_boundary(snippet.len()));
    }

    #[test]
    fn single_character_chinese_queries_match() {
        let (score, snippet) = evaluate("书单", "这周读了三本书", &q("书")).unwrap();
        assert!(score > 0.0);
        assert!(snippet.contains('书'));
    }
}
