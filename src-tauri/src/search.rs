//! tantivy full-text index with CJK-friendly bigram tokenizer.
use serde::Serialize;
use std::path::Path;
use tantivy::query::QueryParser;
use tantivy::schema::{Field, Schema, STORED, TEXT, TextFieldIndexing, Value as _};
use tantivy::tokenizer::{NgramTokenizer, TextAnalyzer};
use tantivy::{Index, IndexReader, IndexWriter, TantivyDocument};

pub struct SearchIndex {
    index: Index,
    reader: IndexReader,
    f_id: Field,
    f_title: Field,
    f_body: Field,
}

#[derive(Serialize, Clone)]
pub struct Hit {
    pub id: i64,
    pub title: String,
    pub snippet: String,
}

fn schema() -> (Schema, Field, Field, Field) {
    let mut b = Schema::builder();
    let opts = TEXT
        .set_indexing_options(
            TextFieldIndexing::default()
                .set_tokenizer("cjk")
                .set_index_option(tantivy::schema::IndexRecordOption::WithFreqsAndPositions),
        )
        .set_stored();
    let f_id = b.add_u64_field("id", STORED | tantivy::schema::INDEXED);
    let f_title = b.add_text_field("title", opts.clone());
    let f_body = b.add_text_field("body", opts);
    (b.build(), f_id, f_title, f_body)
}

impl SearchIndex {
    pub fn open(dir: &Path) -> Result<Self, String> {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let (sch, f_id, f_title, f_body) = schema();
        let index = if dir.join("meta.json").exists() {
            Index::open_in_dir(dir).map_err(|e| e.to_string())?
        } else {
            Index::create_in_dir(dir, sch).map_err(|e| e.to_string())?
        };
        index
            .tokenizers()
            .register("cjk", TextAnalyzer::from(NgramTokenizer::new(2, 2, false).map_err(|e| e.to_string())?));
        let writer = index.writer::<TantivyDocument>(50_000_000).map_err(|e| e.to_string())?;
        drop(writer);
        let reader = index.reader().map_err(|e| e.to_string())?;
        Ok(Self { index, reader, f_id, f_title, f_body })
    }

    /// Acquire the index writer per operation so GUI and MCP can share one workspace.
    /// The writer lock is exclusive; retry while another process holds it.
    fn with_writer<T>(&self, f: impl FnOnce(&mut IndexWriter<TantivyDocument>) -> Result<T, String>) -> Result<T, String> {
        for attempt in 0..60 {
            match self.index.writer::<TantivyDocument>(15_000_000) {
                Ok(mut w) => {
                    let out = f(&mut w);
                    let committed = w.commit().map_err(|e| e.to_string());
                    drop(w);
                    let _ = self.reader.reload();
                    return out.and_then(|v| committed.map(|_| v));
                }
                Err(tantivy::TantivyError::LockFailure(tantivy::directory::error::LockError::LockBusy, _)) => {
                    std::thread::sleep(std::time::Duration::from_millis(100));
                    let _ = attempt;
                }
                Err(e) => return Err(e.to_string()),
            }
        }
        Err("search index busy (writer lock held by another process)".into())
    }

    pub fn upsert(&self, id: i64, title: &str, body: &str) -> Result<(), String> {
        self.with_writer(|w| {
            w.delete_term(tantivy::Term::from_field_u64(self.f_id, id as u64));
            let mut doc = TantivyDocument::new();
            doc.add_u64(self.f_id, id as u64);
            doc.add_text(self.f_title, title);
            doc.add_text(self.f_body, body);
            w.add_document(doc).map_err(|e| e.to_string()).map(|_| ())
        })
    }

    pub fn delete(&self, id: i64) -> Result<(), String> {
        self.with_writer(|w| {
            w.delete_term(tantivy::Term::from_field_u64(self.f_id, id as u64));
            Ok(())
        })
    }

    pub fn clear(&self) -> Result<(), String> {
        self.with_writer(|w| w.delete_all_documents().map_err(|e| e.to_string()).map(|_| ()))
    }

    pub fn query(&self, q: &str, limit: usize) -> Result<Vec<Hit>, String> {
        if q.trim().is_empty() {
            return Ok(vec![]);
        }
        let searcher = self.reader.searcher();
        let mut parser = QueryParser::for_index(&self.index, vec![self.f_title, self.f_body]);
        parser.set_conjunction_by_default();
        let parsed = match parser.parse_query(q) {
            Ok(p) => p,
            Err(e) => return Err(format!("query parse: {e}")),
        };
        let top = searcher
            .search(&parsed, &tantivy::collector::TopDocs::with_limit(limit.max(1)).order_by_score())
            .map_err(|e| e.to_string())?;
        let mut hits = Vec::new();
        for (_score, addr) in top {
            let doc: TantivyDocument = searcher.doc(addr).map_err(|e| e.to_string())?;
            let id = doc.get_first(self.f_id).and_then(|v| v.as_u64()).unwrap_or(0) as i64;
            let title = doc.get_first(self.f_title).and_then(|v| v.as_str()).unwrap_or("").to_string();
            let body = doc.get_first(self.f_body).and_then(|v| v.as_str()).unwrap_or("").to_string();
            hits.push(Hit { id, title, snippet: snippet(&body, q) });
        }
        Ok(hits)
    }
}

fn snippet(body: &str, q: &str) -> String {
    let lower = body.to_lowercase();
    let ql = q.to_lowercase();
    let pos = lower.find(&ql).or_else(|| {
        // fall back to first bigram of the query
        let g: String = ql.chars().take(2).collect();
        lower.find(&g)
    });
    match pos {
        Some(p) => {
            let start = body.char_indices().map(|(i, _)| i).filter(|i| *i <= p).last().unwrap_or(0);
            let from = start.saturating_sub(40);
            let to = (p + q.len() + 60).min(body.len());
            let from = body.char_indices().map(|(i, _)| i).filter(|i| *i <= from).last().unwrap_or(0);
            let to = body.char_indices().map(|(i, _)| i).filter(|i| *i >= to).next().unwrap_or(body.len());
            format!("{}{}{}", if from > 0 { "…" } else { "" }, &body[from..to], if to < body.len() { "…" } else { "" })
        }
        None => body.chars().take(80).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tantivy::tokenizer::TokenStream as _;

    #[test]
    fn cjk_tokens_and_query() {
        let dir = std::env::temp_dir().join(format!("xin-search-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let s = SearchIndex::open(&dir).unwrap();
        s.upsert(1, "中文搜索验证", "全文搜索应当命中这段独特的句子：紫金山天文台观测记录。").unwrap();
        let mut ana = s.index.tokenizer_for_field(s.f_body).unwrap();
        let mut stream = ana.token_stream("紫金山天文台");
        let mut toks = vec![];
        while stream.advance() {
            toks.push(stream.token().text.clone());
        }
        eprintln!("query tokens: {:?}", toks);
        let mut ana2 = s.index.tokenizer_for_field(s.f_body).unwrap();
        let mut st2 = ana2.token_stream("全文搜索应当命中这段独特的句子：紫金山天文台观测记录。");
        let mut btoks = vec![];
        while st2.advance() {
            btoks.push(st2.token().text.clone());
        }
        eprintln!("body tokens: {:?}", btoks);
        for q in ["紫金", "紫金山天文台", "观测记录"] {
            let hits = s.query(q, 10).unwrap();
            eprintln!("query {:?} => {} hits", q, hits.len());
        }
        let hits = s.query("紫金山天文台", 10).unwrap();
        assert_eq!(hits.len(), 1, "full CJK substring must hit");
        assert_eq!(hits[0].title, "中文搜索验证");
        assert!(hits[0].snippet.contains("紫金山"), "snippet: {}", hits[0].snippet);
        s.upsert(1, "中文搜索验证", "更新后的内容：量子计算笔记。").unwrap();
        assert_eq!(s.query("紫金山天文台", 10).unwrap().len(), 0, "old text must be deleted");
        assert_eq!(s.query("量子计算", 10).unwrap().len(), 1, "new text must hit");
        s.delete(1).unwrap();
        assert_eq!(s.query("量子计算", 10).unwrap().len(), 0, "delete removes doc");
        let _ = std::fs::remove_dir_all(&dir);
    }
}