//! 大文本文件的只读分块读取。
//!
//! 背景：`ext_read` 会把整篇文件读成一个 `String` 再经 IPC 交给前端，几十 MB 的文件
//! 会同时撑爆 Rust / JSON / webview / CodeMirror 四份内存。这里给"只是想看看"的大文件
//! 另开一条路：
//!
//! - 建一份**稀疏行索引**：只记住每 `CHECKPOINT_LINES` 行的起始字节偏移，内存与行数无关；
//! - 前端按可视区要哪几行，这里就从最近的检查点 seek 过去，只读那几行；
//! - 文件内容一个字节都不改，写入仍然只走小文件的 `ext_write` 路径（大文件只读）。
//!
//! 编码：BOM 优先；无 BOM 的 UTF-16 按 NUL 分布猜；其余先按整文件严格校验 UTF-8，
//! 失败就按 GB18030（Windows 中文 ANSI 的真凶）解。索引缓存按 (路径, mtime, 大小) 失效。

use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

/// 每隔多少行记一个检查点（越大索引越小，单次跨检查点扫描越久）
pub const CHECKPOINT_LINES: u64 = 512;
/// 单行最多交给前端多少字节（超长单行截断，避免一行几十 MB 又把界面拖死）
pub const MAX_LINE_BYTES: usize = 16 * 1024;
/// 一次最多返回多少行（前端会按可视区拆成小批）
pub const MAX_BATCH_LINES: u64 = 1000;

const READ_BUF: usize = 256 * 1024;
const MAX_CACHED_INDEXES: usize = 6;
const LINE_READ_BUF: usize = 64 * 1024;

#[derive(Debug)]
pub struct LineIndex {
    pub path: String,
    pub size: u64,
    pub mtime: i64,
    pub lines: u64,
    /// utf-8 | utf-8-bom | gb18030 | utf-16le | utf-16be
    pub enc: String,
    /// lf | crlf
    pub eol: String,
    /// (行号, 该行起始字节偏移)；行号从 0 开始，第一个永远是 (0, BOM 之后)
    pub checkpoints: Vec<(u64, u64)>,
}

pub struct LinesChunk {
    pub lines: Vec<String>,
    /// 被截断的超长行数量
    pub truncated: usize,
}

/// 文件正文命中：0 基行号 + 该行文字。大文件搜索逐批读取，不整篇载入。
#[derive(Debug)]
pub struct SearchHit {
    pub line: u64,
    pub text: String,
}

/// 返回待改行的原始字节范围（含换行符），用于只替换目标行、原样复制其余字节。
pub fn line_ranges(
    path: &Path,
    index: &LineIndex,
    targets: &[u64],
) -> Result<BTreeMap<u64, (u64, u64)>, String> {
    let mut out = BTreeMap::new();
    if targets.is_empty() {
        return Ok(out);
    }
    for &line in targets {
        if line >= index.lines {
            return Err(format!("EXT_BAD_LINE:行号超出范围：{}", line + 1));
        }
    }
    let utf16 = index.enc.starts_with("utf-16");
    let mut reader = BufReader::new(File::open(path).map_err(|e| format!("无法打开文件：{e}"))?);
    // BOM 不属于第一行内容；范围从数据区开始，写回时前置字节会原样复制。
    reader.seek(SeekFrom::Start(index.checkpoints[0].1)).map_err(|e| e.to_string())?;
    let mut current = 0u64;
    let mut carry: Option<u8> = None;
    loop {
        let start = reader.stream_position().map_err(|e| e.to_string())?;
        let mut end = None;
        loop {
            let buf = reader.fill_buf().map_err(|e| format!("无法读取文件：{e}"))?;
            if buf.is_empty() {
                break;
            }
            let mut found = None;
            if utf16 {
                let mut i = 0;
                if let Some(a) = carry.take() {
                    let b = buf[0];
                    if is_utf16_newline(index.enc == "utf-16le", a, b) {
                        found = Some(1);
                    } else {
                        i = 1;
                    }
                }
                if found.is_none() {
                    while i + 1 < buf.len() {
                        if is_utf16_newline(index.enc == "utf-16le", buf[i], buf[i + 1]) {
                            found = Some(i + 2);
                            break;
                        }
                        i += 2;
                    }
                    if found.is_none() && (buf.len() - i) % 2 == 1 {
                        carry = Some(buf[buf.len() - 1]);
                    }
                }
            } else if let Some(i) = buf.iter().position(|&b| b == b'\n') {
                found = Some(i + 1);
            }
            if let Some(n) = found {
                end = Some(start + n as u64);
                reader.consume(n);
                break;
            }
            let n = buf.len();
            reader.consume(n);
        }
        let end = end.unwrap_or(index.size);
        if out.len() < targets.len() && targets.contains(&current) {
            out.insert(current, (start, end));
        }
        if end >= index.size || out.len() == targets.len() {
            break;
        }
        current += 1;
    }
    Ok(out)
}

/// 大文件关键字搜索：按索引分批扫描，每个文件最多返回 max_hits 条。
pub fn search_lines(
    path: &Path,
    index: &LineIndex,
    terms: &[String],
    max_hits: usize,
) -> Result<Vec<SearchHit>, String> {
    let mut hits = Vec::new();
    for start in (0..index.lines).step_by(MAX_BATCH_LINES as usize) {
        let chunk = read_lines(path, index, start, MAX_BATCH_LINES)?;
        for (i, text) in chunk.lines.iter().enumerate() {
            let lower = text.to_lowercase();
            if terms.iter().all(|term| lower.contains(term)) {
                hits.push(SearchHit {
                    line: start + i as u64,
                    text: text.clone(),
                });
                if hits.len() >= max_hits {
                    return Ok(hits);
                }
            }
        }
    }
    Ok(hits)
}

struct CacheEntry {
    index: Arc<LineIndex>,
    used: u64,
}

static CACHE: OnceLock<Mutex<HashMap<String, CacheEntry>>> = OnceLock::new();
static SEQ: AtomicU64 = AtomicU64::new(1);

fn mtime_ms(meta: &std::fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// 拿这个文件的行索引（缓存命中就不重新扫描；文件被外部改过会自动重建）。
pub fn index_for(path: &Path) -> Result<Arc<LineIndex>, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("读不到文件信息：{e}"))?;
    if !meta.is_file() {
        return Err("这不是普通文件".into());
    }
    let size = meta.len();
    let mtime = mtime_ms(&meta);
    let key = path.to_string_lossy().to_string();
    let mut cache = CACHE
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .map_err(|_| "行索引缓存不可用".to_string())?;
    if let Some(entry) = cache.get_mut(&key) {
        if entry.index.size == size && entry.index.mtime == mtime {
            entry.used = SEQ.fetch_add(1, Ordering::Relaxed);
            return Ok(entry.index.clone());
        }
    }
    let index = Arc::new(build_index(path, size, mtime)?);
    if cache.len() >= MAX_CACHED_INDEXES {
        if let Some(old) = cache
            .iter()
            .min_by_key(|(_, e)| e.used)
            .map(|(k, _)| k.clone())
        {
            cache.remove(&old);
        }
    }
    cache.insert(
        key,
        CacheEntry {
            index: index.clone(),
            used: SEQ.fetch_add(1, Ordering::Relaxed),
        },
    );
    Ok(index)
}

/// 按行号读一批行（0 基）。文件被外部改了就先重建索引，再按新内容读。
pub fn read_lines(
    path: &Path,
    index: &LineIndex,
    start: u64,
    count: u64,
) -> Result<LinesChunk, String> {
    let start = start.min(index.lines);
    let end = start
        .saturating_add(count.min(MAX_BATCH_LINES))
        .min(index.lines);
    if end <= start {
        return Ok(LinesChunk {
            lines: Vec::new(),
            truncated: 0,
        });
    }
    let (cp_line, cp_off) = checkpoint_before(&index.checkpoints, start);
    let mut file = File::open(path).map_err(|e| format!("无法打开文件：{e}"))?;
    file.seek(SeekFrom::Start(cp_off))
        .map_err(|e| format!("无法定位文件：{e}"))?;
    let reader = BufReader::with_capacity(LINE_READ_BUF, file);
    let mut lines = Vec::with_capacity((end - start) as usize);
    let mut truncated = 0usize;

    if index.enc == "utf-16le" || index.enc == "utf-16be" {
        let mut r = Utf16LineReader::new(reader, index.enc == "utf-16le");
        let mut scratch = Vec::new();
        for _ in cp_line..start {
            r.next_line(0, &mut scratch).map_err(|e| e.to_string())?;
        }
        for _ in start..end {
            let cut = r
                .next_line(MAX_LINE_BYTES, &mut scratch)
                .map_err(|e| e.to_string())?;
            if cut {
                truncated += 1;
            }
            lines.push(decode_line(&scratch, &index.enc));
        }
    } else {
        let mut r = ByteLineReader::new(reader);
        let mut scratch = Vec::new();
        for _ in cp_line..start {
            r.next_line(0, &mut scratch).map_err(|e| e.to_string())?;
        }
        for _ in start..end {
            let cut = r
                .next_line(MAX_LINE_BYTES, &mut scratch)
                .map_err(|e| e.to_string())?;
            if cut {
                truncated += 1;
            }
            lines.push(decode_line(&scratch, &index.enc));
        }
    }

    Ok(LinesChunk { lines, truncated })
}

fn checkpoint_before(checkpoints: &[(u64, u64)], line: u64) -> (u64, u64) {
    let i = checkpoints.partition_point(|(ln, _)| *ln <= line);
    checkpoints[i.saturating_sub(1)]
}

// ---------------------------------------------------------------- 建索引 ——

struct ScanResult {
    lines: u64,
    cps: Vec<(u64, u64)>,
    eol: String,
    utf8_ok: bool,
}

fn build_index(path: &Path, size: u64, mtime: i64) -> Result<LineIndex, String> {
    let (sniffed, bom) = sniff_encoding(path)?;
    let scan = if sniffed == "utf-16le" || sniffed == "utf-16be" {
        scan_utf16(path, bom, sniffed == "utf-16le")?
    } else {
        scan_bytes(path, bom)?
    };
    let enc = if sniffed == "auto" {
        if scan.utf8_ok {
            "utf-8".to_string()
        } else {
            "gb18030".to_string()
        }
    } else {
        sniffed
    };
    Ok(LineIndex {
        path: path.to_string_lossy().to_string(),
        size,
        mtime,
        lines: scan.lines,
        enc,
        eol: scan.eol,
        checkpoints: scan.cps,
    })
}

/// 读文件头猜编码。返回 (编码或 "auto", BOM 字节数)。
fn sniff_encoding(path: &Path) -> Result<(String, u64), String> {
    let mut head = vec![0u8; 8192];
    let n = {
        let mut f = File::open(path).map_err(|e| format!("无法打开文件：{e}"))?;
        f.read(&mut head)
            .map_err(|e| format!("无法读取文件：{e}"))?
    };
    head.truncate(n);
    if head.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return Ok(("utf-8-bom".into(), 3));
    }
    if head.starts_with(&[0xFF, 0xFE]) {
        return Ok(("utf-16le".into(), 2));
    }
    if head.starts_with(&[0xFE, 0xFF]) {
        return Ok(("utf-16be".into(), 2));
    }
    // 无 BOM 的 UTF-16：ASCII 区会有大量 0 字节，按奇偶位置判 LE/BE。
    let sample = head.len().min(4096);
    if sample >= 16 {
        let mut zeros = 0usize;
        let (mut even, mut odd) = (0usize, 0usize);
        for (i, b) in head[..sample].iter().enumerate() {
            if *b == 0 {
                zeros += 1;
                if i % 2 == 0 {
                    even += 1;
                } else {
                    odd += 1;
                }
            }
        }
        if zeros * 4 >= sample {
            return Ok((if odd >= even { "utf-16le" } else { "utf-16be" }.into(), 0));
        }
    }
    Ok(("auto".into(), 0))
}

fn scan_bytes(path: &Path, bom: u64) -> Result<ScanResult, String> {
    let mut f = File::open(path).map_err(|e| format!("无法打开文件：{e}"))?;
    if bom > 0 {
        f.seek(SeekFrom::Start(bom))
            .map_err(|e| format!("无法定位文件：{e}"))?;
    }
    let mut reader = BufReader::with_capacity(READ_BUF, f);
    let mut buf = vec![0u8; READ_BUF];
    let mut pos = bom;
    let mut prev: Option<u8> = None;
    let mut lines: u64 = 0;
    let mut cps = vec![(0u64, bom)];
    let (mut crlf, mut lf) = (0u64, 0u64);
    let mut utf8 = Utf8Check::new();
    let mut at_line_start = true;
    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|e| format!("无法读取文件：{e}"))?;
        if n == 0 {
            break;
        }
        for (i, b) in buf[..n].iter().enumerate() {
            utf8.feed(*b);
            if *b == b'\n' {
                let before = if i > 0 { Some(buf[i - 1]) } else { prev };
                if before == Some(b'\r') {
                    crlf += 1;
                } else {
                    lf += 1;
                }
                lines += 1;
                at_line_start = true;
                if lines % CHECKPOINT_LINES == 0 {
                    cps.push((lines, pos + i as u64 + 1));
                }
            } else {
                at_line_start = false;
            }
        }
        prev = Some(buf[n - 1]);
        pos += n as u64;
    }
    if !at_line_start {
        // 最后一行没有换行符结尾，也算一行
        lines += 1;
    }
    Ok(ScanResult {
        lines,
        cps,
        eol: if crlf > lf { "crlf" } else { "lf" }.into(),
        utf8_ok: utf8.valid(),
    })
}

fn scan_utf16(path: &Path, bom: u64, le: bool) -> Result<ScanResult, String> {
    let mut f = File::open(path).map_err(|e| format!("无法打开文件：{e}"))?;
    if bom > 0 {
        f.seek(SeekFrom::Start(bom))
            .map_err(|e| format!("无法定位文件：{e}"))?;
    }
    let mut reader = BufReader::with_capacity(READ_BUF, f);
    let mut buf = vec![0u8; READ_BUF];
    let mut base = bom; // data[0] 的绝对字节偏移
    let mut carry: Option<u8> = None;
    let mut lines: u64 = 0;
    let mut cps = vec![(0u64, bom)];
    let (mut crlf, mut lf) = (0u64, 0u64);
    let mut prev_cr = false;
    let mut at_line_start = true;
    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|e| format!("无法读取文件：{e}"))?;
        if n == 0 {
            break;
        }
        let mut data = Vec::with_capacity(n + 1);
        if let Some(c) = carry.take() {
            data.push(c);
        }
        data.extend_from_slice(&buf[..n]);
        let even = data.len() & !1;
        let mut k = 0;
        while k + 1 < even {
            let (a, b) = (data[k], data[k + 1]);
            let is_nl = if le {
                a == 0x0A && b == 0x00
            } else {
                a == 0x00 && b == 0x0A
            };
            let is_cr = if le {
                a == 0x0D && b == 0x00
            } else {
                a == 0x00 && b == 0x0D
            };
            if is_nl {
                lines += 1;
                at_line_start = true;
                if prev_cr {
                    crlf += 1;
                } else {
                    lf += 1;
                }
                if lines % CHECKPOINT_LINES == 0 {
                    cps.push((lines, base + k as u64 + 2));
                }
            } else {
                at_line_start = false;
            }
            prev_cr = is_cr;
            k += 2;
        }
        if even < data.len() {
            carry = Some(data[even]);
            base += even as u64;
        } else {
            base += data.len() as u64;
        }
    }
    if !at_line_start {
        lines += 1;
    }
    Ok(ScanResult {
        lines,
        cps,
        eol: if crlf > lf { "crlf" } else { "lf" }.into(),
        utf8_ok: false,
    })
}

struct Utf8Check {
    need: u8,
    lo: u8,
    hi: u8,
    ok: bool,
}

impl Utf8Check {
    fn new() -> Self {
        Self {
            need: 0,
            lo: 0x80,
            hi: 0xBF,
            ok: true,
        }
    }

    fn feed(&mut self, b: u8) {
        if !self.ok {
            return;
        }
        if self.need > 0 {
            if b < self.lo || b > self.hi {
                self.ok = false;
            } else {
                self.need -= 1;
                self.lo = 0x80;
                self.hi = 0xBF;
            }
            return;
        }
        match b {
            0x00..=0x7F => {}
            0xC2..=0xDF => {
                self.need = 1;
                self.lo = 0x80;
                self.hi = 0xBF;
            }
            0xE0 => {
                self.need = 2;
                self.lo = 0xA0;
                self.hi = 0xBF;
            }
            0xE1..=0xEC | 0xEE..=0xEF => {
                self.need = 2;
                self.lo = 0x80;
                self.hi = 0xBF;
            }
            0xED => {
                self.need = 2;
                self.lo = 0x80;
                self.hi = 0x9F;
            }
            0xF0 => {
                self.need = 3;
                self.lo = 0x90;
                self.hi = 0xBF;
            }
            0xF1..=0xF3 => {
                self.need = 3;
                self.lo = 0x80;
                self.hi = 0xBF;
            }
            0xF4 => {
                self.need = 3;
                self.lo = 0x80;
                self.hi = 0x8F;
            }
            _ => self.ok = false,
        }
    }

    fn valid(&self) -> bool {
        self.ok && self.need == 0
    }
}

// ---------------------------------------------------------------- 读行 ——

fn append_capped(out: &mut Vec<u8>, bytes: &[u8], cap: usize, truncated: &mut bool) {
    if out.len() < cap {
        let room = cap - out.len();
        let take = room.min(bytes.len());
        out.extend_from_slice(&bytes[..take]);
        if take < bytes.len() {
            *truncated = true;
        }
    } else if !bytes.is_empty() {
        *truncated = true;
    }
}

/// 按字节找 `\n` 的读行器（UTF-8 / GB18030 这类 ASCII 兼容编码）。
struct ByteLineReader {
    inner: BufReader<File>,
}

impl ByteLineReader {
    fn new(inner: BufReader<File>) -> Self {
        Self { inner }
    }

    /// 读一行（不包含换行符）。返回这一行是否被 `cap` 截断。
    fn next_line(&mut self, cap: usize, out: &mut Vec<u8>) -> std::io::Result<bool> {
        out.clear();
        let mut truncated = false;
        loop {
            let available = self.inner.fill_buf()?;
            if available.is_empty() {
                return Ok(truncated);
            }
            if let Some(i) = available.iter().position(|&b| b == b'\n') {
                append_capped(out, &available[..i], cap, &mut truncated);
                self.inner.consume(i + 1);
                return Ok(truncated);
            }
            let len = available.len();
            append_capped(out, available, cap, &mut truncated);
            self.inner.consume(len);
        }
    }
}

/// 按 UTF-16 码元找换行的读行器（LE / BE 分开判断，避免把普通字符里的 0A 当换行）。
struct Utf16LineReader {
    inner: BufReader<File>,
    le: bool,
    /// 上一次 fill_buf 没凑成完整码元的那个字节
    carry: Option<u8>,
}

impl Utf16LineReader {
    fn new(inner: BufReader<File>, le: bool) -> Self {
        Self {
            inner,
            le,
            carry: None,
        }
    }

    fn next_line(&mut self, cap: usize, out: &mut Vec<u8>) -> std::io::Result<bool> {
        out.clear();
        let mut truncated = false;
        let mut carry = self.carry.take();
        let le = self.le;
        loop {
            let available = self.inner.fill_buf()?;
            if available.is_empty() {
                return Ok(truncated);
            }
            let mut i = 0usize;
            if let Some(a) = carry.take() {
                let b = available[0];
                if is_utf16_newline(le, a, b) {
                    self.inner.consume(1);
                    return Ok(truncated);
                }
                append_capped(out, &[a, b], cap, &mut truncated);
                i = 1;
            }
            while i + 1 < available.len() {
                let (a, b) = (available[i], available[i + 1]);
                if is_utf16_newline(le, a, b) {
                    self.inner.consume(i + 2);
                    return Ok(truncated);
                }
                append_capped(out, &[a, b], cap, &mut truncated);
                i += 2;
            }
            let taken = if i < available.len() {
                // 缓冲区剩一个单字节：先拿住，等下一次 fill_buf 凑成码元；
                // 但要把这个字节从流里消费掉，否则下一次还会读到它。
                carry = Some(available[i]);
                i + 1
            } else {
                i
            };
            if taken > 0 {
                self.inner.consume(taken);
            }
        }
    }
}

fn is_utf16_newline(le: bool, a: u8, b: u8) -> bool {
    if le {
        a == 0x0A && b == 0x00
    } else {
        a == 0x00 && b == 0x0A
    }
}

fn decode_line(bytes: &[u8], enc: &str) -> String {
    let mut s = match enc {
        "utf-16le" => encoding_rs::UTF_16LE.decode(bytes).0.into_owned(),
        "utf-16be" => encoding_rs::UTF_16BE.decode(bytes).0.into_owned(),
        "gb18030" => encoding_rs::GB18030.decode(bytes).0.into_owned(),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    };
    while s.ends_with('\n') || s.ends_with('\r') {
        s.pop();
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn temp_file(tag: &str, bytes: &[u8]) -> std::path::PathBuf {
        static N: AtomicU64 = AtomicU64::new(1);
        let p = std::env::temp_dir().join(format!(
            "xin-bigfile-{tag}-{}-{}.txt",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let mut f = File::create(&p).unwrap();
        f.write_all(bytes).unwrap();
        p
    }

    fn read(path: &Path, start: u64, count: u64) -> (Vec<String>, usize) {
        let idx = index_for(path).unwrap();
        let chunk = read_lines(path, &idx, start, count).unwrap();
        (chunk.lines, chunk.truncated)
    }

    #[test]
    fn index_and_windows_across_checkpoints() {
        let mut text = String::new();
        for i in 0..(CHECKPOINT_LINES * 2 + 37) {
            text.push_str(&format!("line {i}\n"));
        }
        let p = temp_file("windows", text.as_bytes());
        let idx = index_for(&p).unwrap();
        assert_eq!(idx.lines, CHECKPOINT_LINES * 2 + 37);
        assert_eq!(idx.enc, "utf-8");

        let (first, _) = read(&p, 0, 3);
        assert_eq!(first, vec!["line 0", "line 1", "line 2"]);

        // 跨第一个检查点（512）往前读
        let (mid, _) = read(&p, 509, 6);
        assert_eq!(
            mid,
            (509..515).map(|i| format!("line {i}")).collect::<Vec<_>>()
        );

        // 文件末尾附近
        let last = CHECKPOINT_LINES * 2 + 36;
        let (tail, _) = read(&p, last - 2, 10);
        assert_eq!(
            tail,
            (last - 2..=last)
                .map(|i| format!("line {i}"))
                .collect::<Vec<_>>(),
            "超出末尾的部分要被裁掉"
        );

        let (beyond, _) = read(&p, 99_999, 10);
        assert!(beyond.is_empty());
    }

    #[test]
    fn trailing_newline_and_empty_file() {
        let p = temp_file("trailing", b"a\nb");
        assert_eq!(index_for(&p).unwrap().lines, 2);
        let (lines, _) = read(&p, 0, 2);
        assert_eq!(lines, vec!["a", "b"]);

        let p = temp_file("one", b"a\n");
        assert_eq!(index_for(&p).unwrap().lines, 1);

        let p = temp_file("empty", b"");
        let idx = index_for(&p).unwrap();
        assert_eq!(idx.lines, 0);
        assert!(read_lines(&p, &idx, 0, 5).unwrap().lines.is_empty());
    }

    #[test]
    fn crlf_is_trimmed_but_remembered() {
        let p = temp_file("crlf", b"a\r\nb\r\n");
        let idx = index_for(&p).unwrap();
        assert_eq!(idx.lines, 2);
        assert_eq!(idx.eol, "crlf");
        let (lines, _) = read(&p, 0, 2);
        assert_eq!(lines, vec!["a", "b"]);
    }

    #[test]
    fn gbk_file_decodes() {
        let text: String = (0..600).map(|i| format!("第{i}行：会议纪要\n")).collect();
        let bytes = encoding_rs::GB18030.encode(&text).0;
        let p = temp_file("gbk", &bytes);
        let idx = index_for(&p).unwrap();
        assert_eq!(idx.enc, "gb18030");
        assert_eq!(idx.lines, 600);
        let (lines, _) = read(&p, 511, 2);
        assert_eq!(lines, vec!["第511行：会议纪要", "第512行：会议纪要"]);
    }

    #[test]
    fn line_ranges_preserve_crlf_and_utf16() {
        let p = temp_file("ranges-crlf", b"a\r\nb\r\nc");
        let idx = index_for(&p).unwrap();
        let ranges = line_ranges(&p, &idx, &[0, 2]).unwrap();
        assert_eq!(ranges[&0], (0, 3));
        assert_eq!(ranges[&2], (6, 7));

        let text = "甲\n乙\n丙";
        let mut bytes = vec![0xFF, 0xFE];
        for u in text.encode_utf16() { bytes.extend_from_slice(&u.to_le_bytes()); }
        let p = temp_file("ranges-utf16", &bytes);
        let idx = index_for(&p).unwrap();
        let ranges = line_ranges(&p, &idx, &[0, 1, 2]).unwrap();
        assert_eq!(ranges[&0], (2, 6));
        assert_eq!(ranges[&1], (6, 10));
        assert_eq!(ranges[&2], (10, 12));
    }

    #[test]
    fn keyword_search_returns_zero_based_lines() {
        let p = temp_file("keyword-search", "普通\n关键字甲\n普通\n关键字乙".as_bytes());
        let idx = index_for(&p).unwrap();
        let hits = search_lines(&p, &idx, &["关键字".into()], 10).unwrap();
        assert_eq!(hits.iter().map(|h| h.line).collect::<Vec<_>>(), vec![1, 3]);
    }

    #[test]
    fn long_line_is_truncated_but_still_counted() {
        let mut text = String::new();
        text.push_str(&"x".repeat(MAX_LINE_BYTES * 3));
        text.push('\n');
        text.push_str("after\n");
        let p = temp_file("longline", text.as_bytes());
        let idx = index_for(&p).unwrap();
        assert_eq!(idx.lines, 2);
        let chunk = read_lines(&p, &idx, 0, 2).unwrap();
        assert_eq!(chunk.lines[0].len(), MAX_LINE_BYTES);
        assert_eq!(chunk.truncated, 1);
        assert_eq!(chunk.lines[1], "after");
    }

    #[test]
    fn utf16le_with_bom_works() {
        // 注意：encoding_rs 的 `encode()` 对 UTF-16 的 output encoding 是 UTF-8，
        // 不能直接拿来造 UTF-16 字节；这里按码元手工编码。
        fn utf16le(text: &str) -> Vec<u8> {
            let mut bytes = vec![0xFF, 0xFE];
            for u in text.encode_utf16() {
                bytes.extend_from_slice(&u.to_le_bytes());
            }
            bytes
        }

        let text = "第一行\n第二行\r\n第三行\n";
        let p = temp_file("utf16le", &utf16le(text));
        let idx = index_for(&p).unwrap();
        assert_eq!(idx.enc, "utf-16le");
        assert_eq!(idx.lines, 3);
        assert_eq!(idx.eol, "lf");
        let (lines, _) = read(&p, 0, 3);
        assert_eq!(lines, vec!["第一行", "第二行", "第三行"]);
        // 第二个检查点区间内的行也要正确
        let mut text = String::new();
        for i in 0..(CHECKPOINT_LINES + 10) {
            text.push_str(&format!("第{i}行\n"));
        }
        let p = temp_file("utf16le2", &utf16le(&text));
        let (lines, _) = read(&p, CHECKPOINT_LINES - 1, 3);
        assert_eq!(
            lines,
            vec![
                format!("第{}行", CHECKPOINT_LINES - 1),
                format!("第{}行", CHECKPOINT_LINES),
                format!("第{}行", CHECKPOINT_LINES + 1)
            ]
        );
    }

    #[test]
    fn changed_file_rebuilds_index() {
        let p = temp_file("rebuild", b"one\ntwo\n");
        assert_eq!(index_for(&p).unwrap().lines, 2);
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(&p, b"one\ntwo\nthree\n").unwrap();
        assert_eq!(index_for(&p).unwrap().lines, 3);
        let (lines, _) = read(&p, 2, 1);
        assert_eq!(lines, vec!["three"]);
    }
}
