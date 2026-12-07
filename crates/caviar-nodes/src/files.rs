//! Workspace file nodes: `pdf_reader`, `csv_reader`, `backup`.

use std::path::Path;
use std::sync::Arc;

use async_trait::async_trait;
use caviar_core::node::{
    Node, NodeBranch, NodeCategory, NodeContext, NodeField, NodeFieldType as T, NodeOutcome,
};
use rr_value::RRValue;
use serde::Serialize;

use crate::util::{decode, map, opt, opt_bool, opt_i64, opt_nonempty, try_node};

/// Workspace files whose name ends with `suffix` (case-insensitive), sorted by path.
async fn workspace_files_with(ctx: &NodeContext, suffix: &str) -> Result<Vec<String>, String> {
    let files = ctx
        .workspace
        .list_files()
        .await
        .map_err(|e| e.to_string())?;
    Ok(files
        .into_iter()
        .map(|f| f.rel_path)
        .filter(|p| p.to_lowercase().ends_with(suffix))
        .collect())
}

/// A list of workspace paths: a single string or an array of strings.
fn path_list(field: &str, value: &RRValue) -> Result<Vec<String>, String> {
    match value {
        RRValue::String(s) => Ok(vec![s.to_string()]),
        other => decode(field, other),
    }
}

// ======================================================================= pdf_reader

/// Extracts the text of a PDF; pages are separated by form feeds (`\x0c`).
#[async_trait]
pub trait PdfTextExtractor: Send + Sync {
    async fn extract(&self, path: &Path) -> Result<String, String>;
}

/// Runs `pdftotext -layout <file> -` (poppler-utils).
pub struct Pdftotext;

#[async_trait]
impl PdfTextExtractor for Pdftotext {
    async fn extract(&self, path: &Path) -> Result<String, String> {
        let output = tokio::process::Command::new("pdftotext")
            .arg("-layout")
            .arg("-enc")
            .arg("UTF-8")
            .arg(path)
            .arg("-")
            .kill_on_drop(true)
            .output()
            .await
            .map_err(|e| match e.kind() {
                std::io::ErrorKind::NotFound => {
                    "`pdftotext` is not installed (install poppler-utils)".to_owned()
                }
                _ => format!("could not run pdftotext: {e}"),
            })?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(format!("pdftotext failed: {}", stderr.trim()));
        }
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    }
}

#[derive(Debug, Serialize)]
struct PdfPage {
    page: usize,
    text: String,
}

#[derive(Debug, Serialize)]
struct PdfDocument {
    source_file: String,
    page_count: usize,
    full_text: String,
    pages: Vec<PdfPage>,
}

/// Splits extractor output into pages (the trailing form feed ends the last page).
fn split_pages(text: &str) -> Vec<PdfPage> {
    let mut parts: Vec<&str> = text.split('\x0c').collect();
    if parts.len() > 1 && parts.last().is_some_and(|p| p.trim().is_empty()) {
        parts.pop();
    }
    parts
        .into_iter()
        .enumerate()
        .map(|(i, text)| PdfPage {
            page: i + 1,
            text: text.trim_end().to_owned(),
        })
        .collect()
}

/// Extracts the text of workspace PDFs and stores it next to each as `<name>.pdf.json`.
pub struct PdfReader {
    extractor: Arc<dyn PdfTextExtractor>,
}

impl PdfReader {
    pub fn new(extractor: Arc<dyn PdfTextExtractor>) -> Self {
        Self { extractor }
    }
}

impl Default for PdfReader {
    fn default() -> Self {
        Self::new(Arc::new(Pdftotext))
    }
}

#[async_trait]
impl Node for PdfReader {
    fn key(&self) -> &'static str {
        "pdf_reader"
    }
    fn name(&self) -> &'static str {
        "PDF reader"
    }
    fn category(&self) -> NodeCategory {
        NodeCategory::IoExternal
    }
    fn description(&self) -> &'static str {
        "Extracts the text of PDFs in the job workspace (all of them, or `files`) and saves \
         `<name>.pdf.json` with per-page text. Outputs the concatenated `full_text`, ready \
         for an `openrouter` prompt."
    }
    fn inputs(&self) -> Vec<NodeField> {
        vec![
            NodeField::optional(
                "files",
                T::Array,
                "Workspace PDF paths (default: every PDF)",
            ),
            NodeField::optional("fail_if_empty", T::Bool, "Fail when there is no PDF")
                .with_default(false),
        ]
    }
    fn branches(&self, _: &RRValue) -> Vec<NodeBranch> {
        let output = || {
            vec![
                NodeField::required(
                    "files",
                    T::Array,
                    "[{ source_file, json_file, page_count }]",
                ),
                NodeField::required("full_text", T::String, "Text of every PDF"),
                NodeField::required("count", T::Int, "PDFs read"),
            ]
        };
        vec![
            NodeBranch::new("ok", "Read", "At least one PDF was read").with_output(output()),
            NodeBranch::new("empty", "No PDF", "The workspace has no PDF").with_output(output()),
        ]
    }
    async fn run(&self, ctx: &NodeContext, input: RRValue) -> NodeOutcome {
        let fail_if_empty = try_node!(opt_bool(&input, "fail_if_empty", false));
        let mut paths = match opt(&input, "files") {
            Some(v) => try_node!(path_list("files", v)),
            None => Vec::new(),
        };
        if paths.is_empty() {
            paths = try_node!(workspace_files_with(ctx, ".pdf").await);
        }
        if paths.is_empty() {
            if fail_if_empty {
                return NodeOutcome::fail("the job workspace has no PDF");
            }
            return NodeOutcome::next(
                "empty",
                map([
                    ("files", RRValue::Array(vec![])),
                    ("full_text", RRValue::from("")),
                    ("count", RRValue::from(0)),
                ]),
            );
        }

        let mut files = Vec::new();
        let mut texts = Vec::new();
        for rel_path in &paths {
            let abs = match ctx.workspace.resolve_safe(rel_path) {
                Ok(abs) if abs.is_file() => abs,
                _ => return NodeOutcome::fail(format!("`{rel_path}` is not in the job workspace")),
            };
            let text = match self.extractor.extract(&abs).await {
                Ok(text) => text,
                Err(e) => return NodeOutcome::fail(format!("`{rel_path}`: {e}")),
            };
            let pages = split_pages(&text);
            let full_text = pages
                .iter()
                .map(|p| p.text.as_str())
                .collect::<Vec<_>>()
                .join("\n\n");
            let json_file = format!("{rel_path}.json");
            let page_count = pages.len();
            let doc = PdfDocument {
                source_file: rel_path.clone(),
                page_count,
                full_text: full_text.clone(),
                pages,
            };
            try_node!(
                ctx.workspace
                    .write_json(&json_file, &doc)
                    .await
                    .map_err(|e| e.to_string())
            );
            files.push(map([
                ("source_file", RRValue::from(rel_path.as_str())),
                ("json_file", RRValue::from(json_file)),
                ("page_count", RRValue::from(page_count as i64)),
            ]));
            texts.push(full_text);
        }
        let count = files.len() as i64;
        NodeOutcome::next(
            "ok",
            map([
                ("files", RRValue::Array(files)),
                ("full_text", RRValue::from(texts.join("\n\n"))),
                ("count", RRValue::from(count)),
            ]),
        )
    }
}

// ======================================================================= csv_reader

fn delimiter_byte(input: &RRValue) -> Result<u8, String> {
    let raw = crate::util::opt_str(input, "delimiter").unwrap_or(",");
    match raw {
        "\\t" | "\t" | "tab" => Ok(b'\t'),
        s if s.len() == 1 && s.is_ascii() => Ok(s.as_bytes()[0]),
        other => Err(format!("`delimiter` must be one character, got `{other}`")),
    }
}

/// UTF-8 (BOM stripped), falling back to Latin-1 for legacy bank exports.
fn decode_text(bytes: &[u8]) -> String {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_owned(),
        Err(_) => bytes.iter().map(|&b| b as char).collect(),
    }
}

/// Unique, non-empty column names.
fn header_names(raw: Vec<String>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    raw.into_iter()
        .enumerate()
        .map(|(i, name)| {
            let base = match name.trim() {
                "" => format!("col_{}", i + 1),
                n => n.to_owned(),
            };
            let mut name = base.clone();
            let mut n = 2;
            while !seen.insert(name.clone()) {
                name = format!("{base}_{n}");
                n += 1;
            }
            name
        })
        .collect()
}

struct ParsedCsv {
    headers: Vec<String>,
    rows: Vec<RRValue>,
}

fn parse_csv(
    text: &str,
    delimiter: u8,
    has_headers: bool,
    skip_rows: usize,
) -> Result<ParsedCsv, String> {
    let mut reader = csv::ReaderBuilder::new()
        .delimiter(delimiter)
        .has_headers(false)
        .flexible(true)
        .from_reader(text.as_bytes());
    let mut records = reader.records().skip(skip_rows);
    let mut first_row = None;
    let mut headers = if has_headers {
        match records.next() {
            Some(record) => header_names(
                record
                    .map_err(|e| e.to_string())?
                    .iter()
                    .map(str::to_owned)
                    .collect(),
            ),
            None => Vec::new(),
        }
    } else {
        Vec::new()
    };
    if !has_headers {
        first_row = records.next().transpose().map_err(|e| e.to_string())?;
    }
    let mut rows = Vec::new();
    for record in first_row.map(Ok).into_iter().chain(records) {
        let record = record.map_err(|e| match e.position() {
            Some(pos) => format!("line {}: {e}", pos.line()),
            None => e.to_string(),
        })?;
        if record.iter().all(|f| f.trim().is_empty()) {
            continue;
        }
        while headers.len() < record.len() {
            headers.push(format!("col_{}", headers.len() + 1));
        }
        let mut row = RRValue::empty_map();
        if let Some(m) = row.as_map_mut() {
            for (i, name) in headers.iter().enumerate() {
                m.insert(name.clone(), RRValue::from(record.get(i).unwrap_or("")));
            }
        }
        rows.push(row);
    }
    Ok(ParsedCsv { headers, rows })
}

/// Parses a CSV file of the workspace into row maps.
pub struct CsvReader;

#[async_trait]
impl Node for CsvReader {
    fn key(&self) -> &'static str {
        "csv_reader"
    }
    fn name(&self) -> &'static str {
        "CSV reader"
    }
    fn category(&self) -> NodeCategory {
        NodeCategory::IoExternal
    }
    fn description(&self) -> &'static str {
        "Parses a workspace CSV (default: the first one) into rows keyed by header. Handles \
         quoted fields, a UTF-8 BOM and Latin-1 exports. Values stay text: convert amounts \
         with `to_cents`."
    }
    fn inputs(&self) -> Vec<NodeField> {
        vec![
            NodeField::optional("file", T::String, "Workspace path (default: first *.csv)"),
            NodeField::optional("delimiter", T::String, "`,`, `;` or `\\t`").with_default(","),
            NodeField::optional("has_headers", T::Bool, "First row holds column names")
                .with_default(true),
            NodeField::optional("skip_rows", T::Int, "Rows to skip before the header")
                .with_default(0),
        ]
    }
    fn branches(&self, _: &RRValue) -> Vec<NodeBranch> {
        let output = || {
            vec![
                NodeField::required("headers", T::Array, "Column names"),
                NodeField::required("rows", T::Array, "Rows as maps"),
                NodeField::required("count", T::Int, "Row count"),
                NodeField::required("file", T::String, "Parsed file"),
            ]
        };
        vec![
            NodeBranch::new("ok", "Rows", "At least one row").with_output(output()),
            NodeBranch::new("empty", "Empty", "No data rows").with_output(output()),
        ]
    }
    async fn run(&self, ctx: &NodeContext, input: RRValue) -> NodeOutcome {
        let delimiter = try_node!(delimiter_byte(&input));
        let has_headers = try_node!(opt_bool(&input, "has_headers", true));
        let skip_rows = try_node!(opt_i64(&input, "skip_rows")).unwrap_or(0);
        let Ok(skip_rows) = usize::try_from(skip_rows) else {
            return NodeOutcome::fail("`skip_rows` must not be negative");
        };
        let file = match opt_nonempty(&input, "file") {
            Some(file) => file,
            None => match try_node!(workspace_files_with(ctx, ".csv").await)
                .into_iter()
                .next()
            {
                Some(file) => file,
                None => return NodeOutcome::fail("the job workspace has no CSV file"),
            },
        };
        let bytes = try_node!(
            ctx.workspace
                .read_bytes(&file)
                .await
                .map_err(|e| e.to_string())
        );
        let parsed = try_node!(
            parse_csv(&decode_text(&bytes), delimiter, has_headers, skip_rows)
                .map_err(|e| format!("`{file}`: {e}"))
        );
        let count = parsed.rows.len() as i64;
        let branch = if parsed.rows.is_empty() {
            "empty"
        } else {
            "ok"
        };
        NodeOutcome::next(
            branch,
            map([
                (
                    "headers",
                    RRValue::Array(parsed.headers.into_iter().map(RRValue::from).collect()),
                ),
                ("rows", RRValue::Array(parsed.rows)),
                ("count", RRValue::from(count)),
                ("file", RRValue::from(file)),
            ]),
        )
    }
}

// ======================================================================= backup

/// Derived files that `"all"` leaves out unless listed explicitly.
fn is_derived(rel_path: &str) -> bool {
    let lower = rel_path.to_lowercase();
    let name = lower.rsplit('/').next().unwrap_or(&lower);
    lower.ends_with(".pdf.json") || name.contains(".tmp")
}

/// Copies workspace files into permanent storage.
pub struct Backup;

#[async_trait]
impl Node for Backup {
    fn key(&self) -> &'static str {
        "backup"
    }
    fn name(&self) -> &'static str {
        "Backup"
    }
    fn category(&self) -> NodeCategory {
        NodeCategory::IoExternal
    }
    fn description(&self) -> &'static str {
        "Copies workspace files into permanent storage (workspaces are deleted after the \
         job). `files` is \"all\" (default, skipping extracted *.pdf.json), a path, or a list. \
         Pass the `file_ids` to an invoice."
    }
    fn inputs(&self) -> Vec<NodeField> {
        vec![
            NodeField::optional("files", T::Any, "\"all\", a path or a list of paths")
                .with_default("all"),
        ]
    }
    fn branches(&self, _: &RRValue) -> Vec<NodeBranch> {
        vec![
            NodeBranch::new("ok", "Stored", "Files were stored").with_output(vec![
                NodeField::required("file_ids", T::Array, "Stored file ids"),
                NodeField::required("files", T::Array, "[{ id, filename, size_bytes, sha256 }]"),
            ]),
        ]
    }
    async fn run(&self, ctx: &NodeContext, input: RRValue) -> NodeOutcome {
        let paths = match opt(&input, "files") {
            None => None,
            Some(RRValue::String(s)) if s.trim().eq_ignore_ascii_case("all") => None,
            Some(v) => Some(try_node!(path_list("files", v))),
        };
        let paths = match paths {
            Some(paths) => paths,
            None => try_node!(ctx.workspace.list_files().await.map_err(|e| e.to_string()))
                .into_iter()
                .map(|f| f.rel_path)
                .filter(|p| !is_derived(p))
                .collect(),
        };
        let mut ids = Vec::new();
        let mut files = Vec::new();
        for rel_path in paths {
            let stored = try_node!(
                ctx.services
                    .files
                    .copy_from_workspace(&ctx.workspace, &rel_path, None)
                    .await
                    .map_err(|e| format!("`{rel_path}`: {e}"))
            );
            ids.push(RRValue::from(stored.id.to_string()));
            files.push(map([
                ("id", RRValue::from(stored.id.to_string())),
                ("filename", RRValue::from(stored.original_filename)),
                ("size_bytes", RRValue::from(stored.size_bytes as i64)),
                ("sha256", RRValue::from(stored.sha256)),
            ]));
        }
        NodeOutcome::next(
            "ok",
            map([
                ("file_ids", RRValue::Array(ids)),
                ("files", RRValue::Array(files)),
            ]),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_split_on_form_feed() {
        let pages = split_pages("one\n\x0ctwo  \n\x0c");
        assert_eq!(pages.len(), 2);
        assert_eq!((pages[1].page, pages[1].text.as_str()), (2, "two"));
        assert_eq!(split_pages("").len(), 1);
    }

    #[test]
    fn csv_quirks() {
        let text = decode_text(b"\xef\xbb\xbfa;;a\n1;\"x;y\";3;4\n\n");
        let parsed = parse_csv(&text, b';', true, 0).unwrap();
        assert_eq!(parsed.headers, ["a", "col_2", "a_2", "col_4"]);
        assert_eq!(
            parsed.rows[0].get("col_2").and_then(RRValue::as_str),
            Some("x;y")
        );
        assert_eq!(decode_text(b"caf\xe9"), "café");
        let no_headers = parse_csv("1,2\n3,4\n", b',', false, 1).unwrap();
        assert_eq!(no_headers.rows.len(), 1);
        assert_eq!(
            no_headers.rows[0].get("col_1").and_then(RRValue::as_str),
            Some("3")
        );
        assert!(is_derived("a/b.pdf.json") && is_derived(".x.tmp.1") && !is_derived("bill.pdf"));
    }
}
