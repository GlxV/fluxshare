use axum::body::Body;
use std::fs;
use std::io::{Cursor, Read, SeekFrom};

use std::net::{Ipv4Addr, UdpSocket};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::{
    extract::{Path as AxumPath, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{Html, Response},
    routing::get,
    Router,
};
use csv::ReaderBuilder;
use parking_lot::Mutex;
use percent_encoding::{utf8_percent_encode, AsciiSet, CONTROLS};
use rand::{distributions::Alphanumeric, Rng};
use reqwest::redirect::Policy;
use roxmltree::Document;
use serde::Serialize;

use tokio::time::sleep;
use tokio::{
    fs::File,
    io::{AsyncReadExt, AsyncSeekExt},
};

use zip::ZipArchive;

use super::hosted_page::{
    content_type_for_name, format_file_size, preview_kind, render_preview_document_page,
    render_preview_state_page, render_status_page, HostedPageFile, HostedPreviewDocument,
    PreviewDocumentBody, PreviewKind, PreviewTextTone, TextPreviewKind,
};
const TEXT_PREVIEW_MAX_BYTES: u64 = 256 * 1024;
const TEXT_PREVIEW_MAX_CHARS: usize = 80_000;
const CSV_PREVIEW_MAX_ROWS: usize = 40;
const CSV_PREVIEW_MAX_COLUMNS: usize = 8;
const CSV_PREVIEW_MAX_CELL_CHARS: usize = 160;
const DOCX_PREVIEW_MAX_XML_BYTES: u64 = 1_000_000;
const DOCX_PREVIEW_MAX_PARAGRAPHS: usize = 140;
const DOCX_PREVIEW_MAX_CHARS: usize = 90_000;

const FILENAME_ENCODE_SET: &AsciiSet = &CONTROLS
    .add(b'\0')
    .add(b'"')
    .add(b'%')
    .add(b'\'')
    .add(b'(')
    .add(b')')
    .add(b';')
    .add(b'=')
    .add(b'@')
    .add(b'[')
    .add(b']')
    .add(b'{')
    .add(b'}')
    .add(b'<')
    .add(b'>')
    .add(b'/')
    .add(b'?')
    .add(b':')
    .add(b'\\')
    .add(b'|')
    .add(b'*')
    .add(b'&')
    .add(b'#')
    .add(b'+')
    .add(b'^')
    .add(b'`')
    .add(b'$');

#[derive(Clone, Debug)]
struct HostedFile {
    id: u64,
    path: PathBuf,
    name: String,
    size: u64,
    modified_at_ms: Option<u64>,
}

#[derive(Clone)]
struct ServerState {
    manager: TunnelManager,
}
fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

fn random_share_id() -> String {
    rand::thread_rng()
        .sample_iter(&Alphanumeric)
        .take(18)
        .map(char::from)
        .collect()
}

fn metadata_modified_ms(metadata: &fs::Metadata) -> Option<u64> {
    metadata
        .modified()
        .ok()
        .and_then(|value| value.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_millis() as u64)
}

fn ascii_filename_fallback(name: &str) -> String {
    let mut fallback = String::with_capacity(name.len());
    for ch in name.chars() {
        if ch.is_ascii() {
            match ch {
                '"' | '\\' | '/' | ':' | '*' | '?' | '|' | '<' | '>' => fallback.push('_'),
                _ if ch.is_control() => fallback.push('_'),
                _ => fallback.push(ch),
            }
        } else {
            fallback.push('_');
        }
    }
    if fallback.trim().is_empty() {
        "download".into()
    } else {
        fallback
    }
}

fn share_base_path(share_id: &str) -> String {
    format!("/{share_id}")
}

fn hosted_file_matches_snapshot(file: &HostedFile) -> bool {
    match fs::metadata(&file.path) {
        Ok(metadata) => {
            metadata.len() == file.size && metadata_modified_ms(&metadata) == file.modified_at_ms
        }
        Err(_) => false,
    }
}

enum HostedLookupError {
    ShareUnavailable,
    FileUnavailable,
    FileChanged,
}

fn resolve_hosted_file(
    manager: &TunnelManager,
    requested_share_id: &str,
    file_id: Option<u64>,
) -> Result<Option<HostedFile>, HostedLookupError> {
    let state = manager.inner.lock();
    if state.share_id.as_deref() != Some(requested_share_id) {
        return Err(HostedLookupError::ShareUnavailable);
    }

    match file_id {
        Some(file_id) => {
            let file = state
                .files
                .iter()
                .find(|file| file.id == file_id)
                .cloned()
                .ok_or(HostedLookupError::FileUnavailable)?;
            if hosted_file_matches_snapshot(&file) {
                Ok(Some(file))
            } else {
                Err(HostedLookupError::FileChanged)
            }
        }
        None => Ok(None),
    }
}

async fn index_handler(
    State(state): State<ServerState>,
    AxumPath(share_id): AxumPath<String>,
    method: axum::http::Method,
) -> Response {
    match resolve_hosted_file(&state.manager, &share_id, None) {
        Ok(None) => {
            let base_path = share_base_path(&share_id);
            let files = {
                let mut state_guard = state.manager.inner.lock();
                if method == axum::http::Method::GET {
                    state_guard.status.views += 1;
                }
                state_guard
                    .files
                    .iter()
                    .filter(|file| hosted_file_matches_snapshot(file))
                    .map(|file| HostedPageFile {
                        id: file.id,
                        name: file.name.clone(),
                        size: file.size,
                        base_path: base_path.clone(),
                    })
                    .collect::<Vec<_>>()
            };
            let limited = state.manager.inner.lock().options.limit > 0;
            html_response(
                StatusCode::OK,
                super::hosted_page::render_files(&files, limited),
            )
        }
        _ => html_response(
            StatusCode::NOT_FOUND,
            render_status_page(
                "Compartilhamento indisponível",
                "Este link público não corresponde mais ao compartilhamento ativo.",
                true,
            ),
        ),
    }
}

fn parse_range_header(value: &str, total_size: u64) -> Result<Option<(u64, u64)>, ()> {
    let trimmed = value.trim();
    if !trimmed.starts_with("bytes=") {
        return Err(());
    }
    let ranges = &trimmed[6..];
    if ranges.contains(',') || ranges.is_empty() || total_size == 0 {
        return Err(());
    }
    if let Some(rest) = ranges.strip_prefix('-') {
        let suffix: u64 = rest.parse().map_err(|_| ())?;
        if suffix == 0 {
            return Err(());
        }
        let length = suffix.min(total_size);
        let end = total_size - 1;
        let start = total_size - length;
        return Ok(Some((start, end)));
    }
    let (start_str, end_str) = ranges.split_once('-').ok_or(())?;
    let start: u64 = start_str.parse().map_err(|_| ())?;
    let end: u64 = if end_str.is_empty() {
        total_size.checked_sub(1).ok_or(())?
    } else {
        end_str.parse().map_err(|_| ())?
    };
    let end = end.min(total_size - 1);
    if start > end {
        return Err(());
    }
    Ok(Some((start, end)))
}

#[derive(Copy, Clone, Eq, PartialEq)]
enum FileDisposition {
    Attachment,
    Inline,
}

fn html_response(status: StatusCode, html: String) -> Response {
    let mut response = Response::new(Body::from(html));
    *response.status_mut() = status;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-store, max-age=0"),
    );
    response
}

async fn serve_hosted_file(
    file: HostedFile,
    headers: HeaderMap,
    disposition: FileDisposition,
    manager: TunnelManager,
    method: axum::http::Method,
) -> Result<Response, StatusCode> {
    let mut handle = File::open(&file.path)
        .await
        .map_err(|_| StatusCode::NOT_FOUND)?;

    let mut status = StatusCode::OK;
    let mut start = 0u64;
    let mut end = if file.size == 0 {
        0
    } else {
        file.size.saturating_sub(1)
    };

    if let Some(range_header) = headers
        .get(header::RANGE)
        .and_then(|value| value.to_str().ok())
    {
        match parse_range_header(range_header, file.size) {
            Ok(Some((s, e))) => {
                start = s;
                end = e;
                status = StatusCode::PARTIAL_CONTENT;
            }
            Ok(None) => {}
            Err(_) => return Err(StatusCode::RANGE_NOT_SATISFIABLE),
        }
    }

    let bytes_to_read = if file.size == 0 {
        0
    } else {
        end.saturating_sub(start).saturating_add(1)
    };

    if bytes_to_read > 0 {
        handle
            .seek(SeekFrom::Start(start))
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    }

    let body = if method == axum::http::Method::HEAD {
        Body::empty()
    } else {
        metered_body(
            manager,
            handle,
            &file,
            start,
            bytes_to_read,
            &headers,
            disposition,
        )?
    };
    let mut response = Response::new(body);
    *response.status_mut() = status;

    if let Ok(value) = HeaderValue::from_str(&bytes_to_read.to_string()) {
        response.headers_mut().insert(header::CONTENT_LENGTH, value);
    }
    response
        .headers_mut()
        .insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-store, max-age=0"),
    );

    if status == StatusCode::PARTIAL_CONTENT {
        if let Ok(value) =
            HeaderValue::from_str(&format!("bytes {start}-{end}/{total}", total = file.size))
        {
            response.headers_mut().insert(header::CONTENT_RANGE, value);
        }
    }

    if disposition == FileDisposition::Attachment {
        let ascii_name = ascii_filename_fallback(&file.name);
        let encoded_name = utf8_percent_encode(&file.name, FILENAME_ENCODE_SET).to_string();
        let value = format!(
            "attachment; filename=\"{}\"; filename*=UTF-8''{}",
            ascii_name, encoded_name
        );
        if let Ok(header_value) = HeaderValue::from_str(&value) {
            response
                .headers_mut()
                .insert(header::CONTENT_DISPOSITION, header_value);
        }
    } else if let Ok(header_value) = HeaderValue::from_str("inline") {
        response
            .headers_mut()
            .insert(header::CONTENT_DISPOSITION, header_value);
    }

    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(content_type_for_name(&file.name)),
    );
    response.headers_mut().insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );

    Ok(response)
}

struct PreviewBuildError {
    title: &'static str,
    description: String,
}

struct DocxPreviewData {
    blocks: Vec<String>,
    truncated: bool,
}

fn preview_kind_label(kind: PreviewKind) -> &'static str {
    match kind {
        PreviewKind::Image => "Imagem",
        PreviewKind::Video => "Vídeo",
        PreviewKind::Audio => "Áudio",
        PreviewKind::Pdf => "PDF preview",
        PreviewKind::Text(TextPreviewKind::Plain) => "Prévia de texto",
        PreviewKind::Text(TextPreviewKind::Json) => "JSON preview",
        PreviewKind::Text(TextPreviewKind::Csv) => "CSV preview",
        PreviewKind::Text(TextPreviewKind::Markdown) => "Markdown preview",
        PreviewKind::Docx => "DOCX preview",
    }
}

fn preview_summary(kind_label: &str, file_size: u64, truncated: bool) -> String {
    if truncated {
        format!("{kind_label} · trecho de {}", format_file_size(file_size))
    } else {
        format!("{kind_label} - {}", format_file_size(file_size))
    }
}

fn excerpt_note(kind_label: &str, file_size: u64, max_bytes: u64) -> String {
    format!(
        "Exibindo os primeiros {} nesta {}. Baixe o arquivo original para ver o conteúdo completo da {}.",
        format_file_size(max_bytes.min(file_size)),
        kind_label.to_ascii_lowercase(),
        kind_label.to_ascii_lowercase()
    )
}

fn clamp_chars(value: &str, max_chars: usize) -> (String, bool) {
    let mut output = String::new();
    let mut count = 0usize;
    for ch in value.chars() {
        if count == max_chars {
            return (output, true);
        }
        output.push(ch);
        count += 1;
    }
    (output, false)
}

fn join_preview_notes(notes: Vec<String>) -> Option<String> {
    let filtered = notes
        .into_iter()
        .filter(|note| !note.trim().is_empty())
        .collect::<Vec<_>>();

    if filtered.is_empty() {
        None
    } else {
        Some(filtered.join(" "))
    }
}

fn truncate_cell(value: &str) -> (String, bool) {
    let trimmed = value.trim();
    let mut output = String::new();
    let mut count = 0usize;
    for ch in trimmed.chars() {
        if count == CSV_PREVIEW_MAX_CELL_CHARS {
            output.push_str("...");
            return (output, true);
        }
        output.push(ch);
        count += 1;
    }
    (output, false)
}

fn normalize_docx_block(value: &str) -> String {
    value
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

async fn read_preview_prefix(
    file: &HostedFile,
    max_bytes: u64,
) -> Result<Vec<u8>, PreviewBuildError> {
    let read_limit = file.size.min(max_bytes);
    let handle = File::open(&file.path)
        .await
        .map_err(|_| PreviewBuildError {
            title: "Prévia indisponível",
            description: "The shared file could not be opened for inline preview.".to_string(),
        })?;
    let mut bytes = Vec::with_capacity(read_limit as usize);
    handle
        .take(read_limit)
        .read_to_end(&mut bytes)
        .await
        .map_err(|_| PreviewBuildError {
            title: "Prévia indisponível",
            description: "FluxShare could not read the shared file for inline preview.".to_string(),
        })?;
    Ok(bytes)
}

async fn build_plain_text_preview(
    file: &HostedFile,
    kind: TextPreviewKind,
) -> Result<HostedPreviewDocument, PreviewBuildError> {
    let kind_label = preview_kind_label(PreviewKind::Text(kind));
    let bytes = read_preview_prefix(file, TEXT_PREVIEW_MAX_BYTES).await?;
    let mut notes = Vec::new();
    let mut preview_text = String::from_utf8_lossy(&bytes).replace('\u{feff}', "");
    let file_truncated = file.size > TEXT_PREVIEW_MAX_BYTES;

    if file_truncated {
        notes.push(excerpt_note(kind_label, file.size, TEXT_PREVIEW_MAX_BYTES));
    }

    let mut tone = PreviewTextTone::Monospace;
    let mut wrap = false;

    if matches!(kind, TextPreviewKind::Markdown) {
        tone = PreviewTextTone::Prose;
        wrap = true;
    }

    if matches!(kind, TextPreviewKind::Json) && !file_truncated {
        match serde_json::from_slice::<serde_json::Value>(&bytes) {
            Ok(value) => {
                preview_text =
                    serde_json::to_string_pretty(&value).unwrap_or_else(|_| preview_text.clone());
            }
            Err(_) => {
                notes.push(
                    "The JSON payload could not be reformatted cleanly, so FluxShare is showing the raw text excerpt."
                        .to_string(),
                );
            }
        }
    }

    let (preview_text, text_truncated) = clamp_chars(&preview_text, TEXT_PREVIEW_MAX_CHARS);
    if text_truncated {
        notes.push(
            "Only the first part of the document text is shown here. Download the file for the complete content."
                .to_string(),
        );
    }

    Ok(HostedPreviewDocument {
        name: file.name.clone(),
        kind_label: kind_label.to_string(),
        summary: preview_summary(kind_label, file.size, file_truncated || text_truncated),
        note: join_preview_notes(notes),
        body: PreviewDocumentBody::Text {
            text: preview_text,
            tone,
            wrap,
        },
    })
}

async fn build_csv_preview(file: &HostedFile) -> Result<HostedPreviewDocument, PreviewBuildError> {
    let kind_label = preview_kind_label(PreviewKind::Text(TextPreviewKind::Csv));
    let bytes = read_preview_prefix(file, TEXT_PREVIEW_MAX_BYTES).await?;
    let file_truncated = file.size > TEXT_PREVIEW_MAX_BYTES;
    let mut notes = Vec::new();
    let mut rows = Vec::new();
    let mut max_columns = 0usize;
    let mut row_truncated = false;
    let mut column_truncated = false;
    let mut parse_interrupted = false;

    let mut reader = ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .from_reader(Cursor::new(bytes));

    for record in reader.records() {
        if rows.len() >= CSV_PREVIEW_MAX_ROWS {
            row_truncated = true;
            break;
        }

        match record {
            Ok(record) => {
                let mut row = Vec::new();
                for (index, field) in record.iter().enumerate() {
                    if index >= CSV_PREVIEW_MAX_COLUMNS {
                        column_truncated = true;
                        break;
                    }

                    let (cell, cell_truncated) = truncate_cell(field);
                    if cell_truncated {
                        column_truncated = true;
                    }
                    row.push(cell);
                }

                max_columns = max_columns.max(row.len());
                rows.push(row);
            }
            Err(_) => {
                parse_interrupted = true;
                break;
            }
        }
    }

    if rows.is_empty() {
        return Err(PreviewBuildError {
            title: "CSV preview unavailable",
            description:
                "FluxShare could not extract readable rows from this CSV file. Download the original file to inspect it."
                    .to_string(),
        });
    }

    if file_truncated {
        notes.push(excerpt_note(kind_label, file.size, TEXT_PREVIEW_MAX_BYTES));
    }
    if row_truncated {
        notes.push(format!(
            "Only the first {CSV_PREVIEW_MAX_ROWS} rows are shown in the inline preview."
        ));
    }
    if column_truncated {
        notes.push(format!(
            "Only the first {CSV_PREVIEW_MAX_COLUMNS} columns are shown here."
        ));
    }
    if parse_interrupted {
        notes.push(
            "The CSV preview stopped before the end of the file, likely because the excerpt ends inside a quoted row."
                .to_string(),
        );
    }

    let columns = (0..max_columns)
        .map(|index| format!("Column {}", index + 1))
        .collect::<Vec<_>>();

    for row in &mut rows {
        while row.len() < max_columns {
            row.push(String::new());
        }
    }

    Ok(HostedPreviewDocument {
        name: file.name.clone(),
        kind_label: kind_label.to_string(),
        summary: preview_summary(
            kind_label,
            file.size,
            file_truncated || row_truncated || column_truncated || parse_interrupted,
        ),
        note: join_preview_notes(notes),
        body: PreviewDocumentBody::Table { columns, rows },
    })
}

fn extract_docx_preview(path: &PathBuf) -> Result<DocxPreviewData, PreviewBuildError> {
    const WORD_NS: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

    let docx_file = std::fs::File::open(path).map_err(|_| PreviewBuildError {
        title: "DOCX preview unavailable",
        description: "FluxShare could not open this DOCX package for inline preview.".to_string(),
    })?;
    let mut archive = ZipArchive::new(docx_file).map_err(|_| PreviewBuildError {
        title: "DOCX preview unavailable",
        description: "This DOCX package could not be read safely for inline preview.".to_string(),
    })?;
    let mut document_xml = archive
        .by_name("word/document.xml")
        .map_err(|_| PreviewBuildError {
            title: "DOCX preview unavailable",
            description: "This DOCX file does not contain a readable Word document payload."
                .to_string(),
        })?;

    if document_xml.size() > DOCX_PREVIEW_MAX_XML_BYTES {
        return Err(PreviewBuildError {
            title: "DOCX preview unavailable",
            description: "This document is too large for a safe inline preview. Download the original DOCX to view the full layout."
                .to_string(),
        });
    }

    let mut xml = String::new();
    document_xml
        .read_to_string(&mut xml)
        .map_err(|_| PreviewBuildError {
            title: "DOCX preview unavailable",
            description: "FluxShare could not extract text from this DOCX document.".to_string(),
        })?;

    let document = Document::parse(&xml).map_err(|_| PreviewBuildError {
        title: "DOCX preview unavailable",
        description: "FluxShare could not parse the extracted DOCX content for preview."
            .to_string(),
    })?;

    let mut blocks = Vec::new();
    let mut total_chars = 0usize;
    let mut truncated = false;

    for paragraph in document
        .descendants()
        .filter(|node| node.has_tag_name((WORD_NS, "p")))
    {
        let mut paragraph_text = String::new();
        for node in paragraph.descendants() {
            if node.has_tag_name((WORD_NS, "t")) {
                if let Some(text) = node.text() {
                    paragraph_text.push_str(text);
                }
            } else if node.has_tag_name((WORD_NS, "tab")) {
                paragraph_text.push('\t');
            } else if node.has_tag_name((WORD_NS, "br")) || node.has_tag_name((WORD_NS, "cr")) {
                paragraph_text.push('\n');
            }
        }

        let normalized = normalize_docx_block(&paragraph_text);
        if normalized.is_empty() {
            continue;
        }

        let next_chars = normalized.chars().count();
        if blocks.len() >= DOCX_PREVIEW_MAX_PARAGRAPHS
            || total_chars + next_chars > DOCX_PREVIEW_MAX_CHARS
        {
            truncated = true;
            break;
        }

        total_chars += next_chars;
        blocks.push(normalized);
    }

    if blocks.is_empty() {
        return Err(PreviewBuildError {
            title: "DOCX preview unavailable",
            description: "FluxShare did not find readable paragraph text in this DOCX document."
                .to_string(),
        });
    }

    Ok(DocxPreviewData { blocks, truncated })
}

async fn build_docx_preview(file: &HostedFile) -> Result<HostedPreviewDocument, PreviewBuildError> {
    let path = file.path.clone();
    let extracted = tauri::async_runtime::spawn_blocking(move || extract_docx_preview(&path))
        .await
        .map_err(|_| PreviewBuildError {
            title: "DOCX preview unavailable",
            description: "FluxShare could not finish preparing the DOCX preview.".to_string(),
        })??;

    let kind_label = preview_kind_label(PreviewKind::Docx);
    let mut notes = vec![
        "This reading view is generated from extracted DOCX text. Layout, tables, images and pagination can differ from the original document."
            .to_string(),
    ];
    if extracted.truncated {
        notes.push(
            "Only the first readable sections are shown here. Download the original DOCX for the full content."
                .to_string(),
        );
    }

    Ok(HostedPreviewDocument {
        name: file.name.clone(),
        kind_label: kind_label.to_string(),
        summary: preview_summary(kind_label, file.size, extracted.truncated),
        note: join_preview_notes(notes),
        body: PreviewDocumentBody::Blocks {
            blocks: extracted.blocks,
        },
    })
}

async fn build_preview_document(
    file: &HostedFile,
    kind: PreviewKind,
) -> Result<HostedPreviewDocument, PreviewBuildError> {
    match kind {
        PreviewKind::Text(TextPreviewKind::Csv) => build_csv_preview(file).await,
        PreviewKind::Text(text_kind) => build_plain_text_preview(file, text_kind).await,
        PreviewKind::Docx => build_docx_preview(file).await,
        _ => Err(PreviewBuildError {
            title: "Prévia indisponível",
            description: "This file type is not rendered through the document preview pipeline."
                .to_string(),
        }),
    }
}

async fn download_handler(
    State(state): State<ServerState>,
    AxumPath((share_id, id)): AxumPath<(String, u64)>,
    headers: HeaderMap,
    method: axum::http::Method,
) -> Response {
    let file = match resolve_hosted_file(&state.manager, &share_id, Some(id)) {
        Ok(Some(file)) => Some(file),
        Err(HostedLookupError::FileChanged) => {
            return html_response(
                StatusCode::GONE,
                render_status_page(
                    "Arquivo alterado",
                    "O arquivo original mudou depois que este link foi criado. Gere um novo compartilhamento para publicar a nova versao.",
                    true,
                ),
            )
        }
        _ => {
            return html_response(
                StatusCode::NOT_FOUND,
                render_status_page(
                    "Arquivo indisponivel",
                    "Este arquivo nao esta mais disponivel para download. O compartilhamento pode ter expirado ou ter sido encerrado.",
                    true,
                ),
            )
        }
    };

    let Some(file) = file else {
        return html_response(
            StatusCode::NOT_FOUND,
            render_status_page(
                "Arquivo indisponível",
                "Este arquivo não está mais disponível para download. O compartilhamento pode ter expirado ou ter sido encerrado.",
                true,
            ),
        );
    };

    match serve_hosted_file(file, headers, FileDisposition::Attachment,state.manager,method).await {
        Ok(response) => response,
        Err(StatusCode::RANGE_NOT_SATISFIABLE) => html_response(
            StatusCode::RANGE_NOT_SATISFIABLE,
            render_status_page(
                "Faixa inválida",
                "O navegador pediu um trecho do arquivo que não existe mais neste compartilhamento.",
                true,
            ),
        ),
        Err(StatusCode::TOO_MANY_REQUESTS)=>html_response(StatusCode::TOO_MANY_REQUESTS,render_status_page("Limite atingido","Tente novamente mais tarde.",true)),
        Err(_) => html_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            render_status_page(
                "Falha ao preparar o download",
                "O arquivo existe, mas não pôde ser transmitido agora. Atualize a página e tente novamente.",
                true,
            ),
        ),
    }
}

async fn preview_handler(
    State(state): State<ServerState>,
    AxumPath((share_id, id)): AxumPath<(String, u64)>,
    headers: HeaderMap,
    method: axum::http::Method,
) -> Response {
    let file = match resolve_hosted_file(&state.manager, &share_id, Some(id)) {
        Ok(Some(file)) => Some(file),
        Err(HostedLookupError::FileChanged) => return html_response(
            StatusCode::GONE,
            render_preview_state_page(
                "Changed file",
                "Preview",
                "Preview expired",
                "This file changed after the share was created. Ask the sender for a fresh link.",
                None,
                None,
            ),
        ),
        _ => None,
    };

    let Some(file) = file else {
        return html_response(
            StatusCode::NOT_FOUND,
            render_preview_state_page(
                "Missing file",
                "Preview",
                "Prévia indisponível",
                "This preview is no longer available. The file may have expired or the sender may have stopped sharing it.",
                None,
                None,
            ),
        );
    };
    let base_path = share_base_path(&share_id);

    let Some(kind) = preview_kind(&file.name) else {
        return html_response(
            StatusCode::NOT_FOUND,
            render_preview_state_page(
                &file.name,
                "Preview",
                "Preview not supported",
                "This file type does not expose a safe inline renderer yet. Download the original file to open it locally.",
                Some(&format!("{base_path}/download/{}", file.id)),
                Some("Baixar original"),
            ),
        );
    };

    match kind {
        PreviewKind::Image | PreviewKind::Video | PreviewKind::Audio | PreviewKind::Pdf => {
            let download_url = format!("{base_path}/download/{}", file.id);
            let file_name = file.name.clone();
            match serve_hosted_file(file, headers, FileDisposition::Inline,state.manager,method).await {
                Ok(response) => response,
                Err(StatusCode::RANGE_NOT_SATISFIABLE) => html_response(
                    StatusCode::RANGE_NOT_SATISFIABLE,
                    render_preview_state_page(
                        &file_name,
                        preview_kind_label(kind),
                        "Intervalo inválido",
                        "The browser requested a byte range that is no longer available for this preview. Refresh the page and try again.",
                        Some(&download_url),
                        Some("Baixar original"),
                    ),
                ),
                Err(_) => html_response(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    render_preview_state_page(
                        &file_name,
                        preview_kind_label(kind),
                        "Prévia indisponível",
                        "FluxShare could not stream this preview right now. The original download may still be available.",
                        Some(&download_url),
                        Some("Baixar original"),
                    ),
                ),
            }
        }
        PreviewKind::Text(_) | PreviewKind::Docx => match build_preview_document(&file, kind).await
        {
            Ok(document) => html_response(StatusCode::OK, render_preview_document_page(&document)),
            Err(error) => html_response(
                StatusCode::OK,
                render_preview_state_page(
                    &file.name,
                    preview_kind_label(kind),
                    error.title,
                    &error.description,
                    Some(&format!("{base_path}/download/{}", file.id)),
                    Some("Baixar original"),
                ),
            ),
        },
    }
}

async fn raw_preview_handler(
    State(state): State<ServerState>,
    AxumPath((share_id, id)): AxumPath<(String, u64)>,
    headers: HeaderMap,
    method: axum::http::Method,
) -> Response {
    let file = match resolve_hosted_file(&state.manager, &share_id, Some(id)) {
        Ok(Some(file)) => Some(file),
        Err(HostedLookupError::FileChanged) => return html_response(
            StatusCode::GONE,
            render_preview_state_page(
                "Changed file",
                "Preview",
                "Preview expired",
                "This file changed after the share was created. Ask the sender for a fresh link.",
                None,
                None,
            ),
        ),
        _ => None,
    };

    let Some(file) = file else {
        return html_response(
            StatusCode::NOT_FOUND,
            render_preview_state_page(
                "Missing file",
                "Preview",
                "Prévia indisponível",
                "This preview is no longer available. The file may have expired or the sender may have stopped sharing it.",
                None,
                None,
            ),
        );
    };
    let base_path = share_base_path(&share_id);

    let Some(kind) = preview_kind(&file.name) else {
        return html_response(
            StatusCode::NOT_FOUND,
            render_preview_state_page(
                &file.name,
                "Preview",
                "Preview not supported",
                "This file type does not expose a raw inline preview stream. Download the original file to open it locally.",
                Some(&format!("{base_path}/download/{}", file.id)),
                Some("Baixar original"),
            ),
        );
    };

    match kind {
        PreviewKind::Image | PreviewKind::Video | PreviewKind::Audio | PreviewKind::Pdf => {
            let download_url = format!("{base_path}/download/{}", file.id);
            let file_name = file.name.clone();
            match serve_hosted_file(file, headers, FileDisposition::Inline,state.manager,method).await {
                Ok(response) => response,
                Err(StatusCode::RANGE_NOT_SATISFIABLE) => html_response(
                    StatusCode::RANGE_NOT_SATISFIABLE,
                    render_preview_state_page(
                        &file_name,
                        preview_kind_label(kind),
                        "Intervalo inválido",
                        "The browser requested a byte range that is no longer available for this preview. Refresh the page and try again.",
                        Some(&download_url),
                        Some("Baixar original"),
                    ),
                ),
                Err(_) => html_response(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    render_preview_state_page(
                        &file_name,
                        preview_kind_label(kind),
                        "Prévia indisponível",
                        "FluxShare could not stream this preview right now. The original download may still be available.",
                        Some(&download_url),
                        Some("Baixar original"),
                    ),
                ),
            }
        }
        PreviewKind::Text(_) | PreviewKind::Docx => html_response(
            StatusCode::NOT_FOUND,
            render_preview_state_page(
                &file.name,
                preview_kind_label(kind),
                "Open the reading view instead",
                "This file uses FluxShare's document preview renderer rather than a raw inline media stream.",
                Some(&format!("{base_path}/preview/{}", file.id)),
                Some("Open preview"),
            ),
        ),
    }
}

fn extract_url(line: &str) -> Option<String> {
    let start = line
        .find("https://")
        .or_else(|| line.find("http://"))
        .or_else(|| line.find("trycloudflare.com"))?;

    let raw = &line[start..];
    let token = raw
        .split(|ch: char| {
            ch.is_whitespace() || matches!(ch, '"' | '\'' | '<' | '>' | '\u{1b}' | '(' | ')')
        })
        .next()?
        .trim_matches(|ch: char| matches!(ch, '"' | '\'' | '`'))
        .trim_end_matches(|ch: char| matches!(ch, '.' | ',' | ';' | ':' | ')' | ']' | '}'));

    let candidate = if token.starts_with("http://") || token.starts_with("https://") {
        token.to_string()
    } else {
        format!("https://{token}")
    };

    url::Url::parse(&candidate)
        .ok()
        .filter(|url| {
            url.host_str()
                .map(|host| host != "trycloudflare.com" && host.ends_with(".trycloudflare.com"))
                .unwrap_or(false)
        })
        .map(|url| url.to_string())
}

use axum::{
    extract::{Form, Request},
    middleware::{self, Next},
    response::IntoResponse,
    routing::post,
};
use serde::Deserialize;
use subtle::ConstantTimeEq;
use tokio::io::{AsyncBufReadExt, BufReader};

#[derive(Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Options {
    lan: bool,
    password: String,
    minutes: u32,
    limit: u32,
    kib: u32,
}
#[derive(Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    id: String,
    phase: String,
    url: Option<String>,
    error: Option<String>,
    expires: u64,
    dns_notice: bool,
    component_progress: Option<u8>,
    views: u64,
    traffic: u64,
    completed: u32,
    downloads: Vec<Download>,
    logs: Vec<String>,
}
#[derive(Clone, Serialize)]
struct Download {
    id: String,
    name: String,
    size: u64,
    bytes: u64,
    traffic: u64,
    active: bool,
    done: bool,
    confirmed: bool,
    #[serde(skip)]
    ranges: Vec<(u64, u64)>,
}
impl Download {
    // Keep disjoint half-open intervals. A retry must never count the same bytes twice.
    fn add(&mut self, start: u64, end: u64) {
        self.traffic += end - start;
        let mut range = (start, end);
        self.ranges.retain(|&(a, b)| {
            if b < range.0 || a > range.1 {
                return true;
            }
            range = (range.0.min(a), range.1.max(b));
            false
        });
        self.ranges.push(range);
        self.bytes = self.ranges.iter().map(|(a, b)| b - a).sum();
        self.done = self.bytes == self.size;
    }
}
#[derive(Default)]
struct TunnelState {
    status: Status,
    share_id: Option<String>,
    files: Vec<HostedFile>,
    options: Options,
    archives: Vec<PathBuf>,
    auth: String,
    next_send: Option<Instant>,
    drain: Option<Instant>,
    closed: bool,
}
impl TunnelState {
    fn expired(&self) -> bool {
        self.closed || (self.status.expires != 0 && now_ms() >= self.status.expires)
    }
    fn phase(&mut self, phase: &str, message: &str) {
        self.status.phase = phase.into();
        self.status.logs.push(format!("{} {}", now_ms(), message));
        if self.status.logs.len() > 80 {
            self.status.logs.remove(0);
        }
    }
    fn open(&mut self, url: String) {
        if self.options.minutes > 0 && self.status.expires == 0 {
            self.status.expires = now_ms() + self.options.minutes as u64 * 60000;
        }
        self.status.url = Some(url);
        self.phase("online", "Link verificado");
    }
    fn begin(&mut self, id: String, file: &HostedFile) -> Result<(), StatusCode> {
        let limit = self.options.limit;
        let s = &mut self.status;
        let busy = StatusCode::TOO_MANY_REQUESTS;
        if limit > 0
            && s.completed + s.downloads.iter().filter(|d| d.active).count() as u32 >= limit
        {
            return Err(busy);
        }
        if let Some(d) = s.downloads.iter_mut().find(|d| d.id == id) {
            if d.active || d.done || d.ranges.len() > 1024 {
                return Err(busy);
            }
            d.active = true;
            return Ok(());
        }
        if s.downloads.len() >= 200 {
            let index = s.downloads.iter().position(|d| !d.active).ok_or(busy)?;
            s.downloads.remove(index);
        }
        s.downloads.push(Download {
            id,
            name: file.name.clone(),
            size: file.size,
            active: true,
            bytes: 0,
            traffic: 0,
            confirmed: false,
            done: false,
            ranges: vec![],
        });
        Ok(())
    }
}
#[derive(Default, Clone)]
struct TunnelManager {
    inner: Arc<Mutex<TunnelState>>,
}
struct Meter {
    session: TunnelManager,
    id: Option<String>,
}
impl Drop for Meter {
    fn drop(&mut self) {
        if let Some(id) = &self.id {
            if let Some(d) = self
                .session
                .inner
                .lock()
                .status
                .downloads
                .iter_mut()
                .find(|d| &d.id == id)
            {
                d.active = false;
            }
        }
    }
}
impl Meter {
    fn record(&self, start: u64, end: u64) {
        let mut state = self.session.inner.lock();
        state.status.traffic += end - start;
        if let Some(id) = &self.id {
            if let Some(d) = state.status.downloads.iter_mut().find(|d| &d.id == id) {
                d.add(start, end);
                if d.done {
                    d.active = false;
                    state.status.completed += 1;
                    if state.options.limit != 0 && state.status.completed >= state.options.limit {
                        state.drain = Some(Instant::now());
                        state.status.url = None;
                        state.phase("draining", "Limite atingido. Finalizando conexão");
                    }
                }
            }
        }
    }
}
fn metered_body(
    session: TunnelManager,
    mut file: File,
    meta: &HostedFile,
    start: u64,
    len: u64,
    headers: &HeaderMap,
    disposition: FileDisposition,
) -> Result<Body, StatusCode> {
    let id = if disposition == FileDisposition::Attachment {
        let key = headers
            .get("x-flux-id")
            .and_then(|x| x.to_str().ok())
            .map(String::from)
            .unwrap_or_else(random_share_id);
        let id = format!("{}-{key}", meta.id);
        session.inner.lock().begin(id.clone(), meta)?;
        Some(id)
    } else {
        None
    };
    let meter = Meter { session, id };
    if len == 0 {
        meter.record(0, 0);
        return Ok(Body::empty());
    }
    let stream = async_stream::try_stream! {
        let mut offset=start;
        while offset<start+len {
            let (count,due)={
                let mut state=meter.session.inner.lock();
                if state.expired(){break;}
                let rate=state.options.kib as u64*1024;
                let chunk=if rate==0{131072}else{(rate/8).clamp(128,131072)};
                let count=chunk.min(start+len-offset);
                let now=Instant::now();
                let due=if rate==0{now}else{
                    let due=state.next_send.unwrap_or(now).max(now)+Duration::from_secs_f64(count as f64/rate as f64);
                    state.next_send=Some(due);due
                };
                (count,due)
            };
            if due>Instant::now(){tokio::time::sleep_until(due.into()).await;}
            if meter.session.inner.lock().expired(){break;}
            let mut buf=vec![0;count as usize];
            file.read_exact(&mut buf).await?;
            meter.record(offset,offset+count);
            offset+=count;
            yield bytes::Bytes::from(buf);
        }
    };
    fn body<
        S: futures_core::Stream<Item = Result<bytes::Bytes, std::io::Error>> + Send + 'static,
    >(
        s: S,
    ) -> Body {
        Body::from_stream(s)
    }
    Ok(body(stream))
}

async fn gate(State(state): State<ServerState>, mut req: Request, next: Next) -> Response {
    let path = req.uri().path().to_string();
    let mut response = {
        let s = state.manager.inner.lock();
        let Some(id) = s.share_id.as_deref() else {
            return StatusCode::GONE.into_response();
        };
        if s.expired()
            || !path
                .trim_start_matches('/')
                .split('/')
                .next()
                .is_some_and(|p| p == id)
        {
            return StatusCode::NOT_FOUND.into_response();
        }
        if s.drain.is_some() && !path.contains("/receipt/") {
            return StatusCode::GONE.into_response();
        }
        if s.options.limit > 0 && path.contains("/preview/") {
            return StatusCode::NOT_FOUND.into_response();
        }
        let login = format!("/{id}/unlock");
        if !s.options.password.is_empty()
            && path != login
            && !req
                .headers()
                .get(header::COOKIE)
                .and_then(|v| v.to_str().ok())
                .is_some_and(|v| {
                    v.split(';')
                        .any(|c| c.trim() == format!("flux_{id}={}", s.auth))
                })
        {
            Some(html_response(
                StatusCode::UNAUTHORIZED,
                super::hosted_page::login(&login, false),
            ))
        } else {
            None
        }
    };
    if response.is_none() {
        req.headers_mut().remove("x-flux-id");
        if let Some(k) = req
            .uri()
            .query()
            .and_then(|q| q.strip_prefix("ticket="))
            .filter(|k| {
                k.len() >= 16 && k.len() <= 64 && k.bytes().all(|b| b.is_ascii_alphanumeric())
            })
        {
            let v = HeaderValue::from_str(k).unwrap();
            req.headers_mut().insert("x-flux-id", v);
        }
        response = Some(next.run(req).await);
    }
    let mut r = response.unwrap();
    r.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    r.headers_mut()
        .insert("referrer-policy", HeaderValue::from_static("no-referrer"));
    r.headers_mut().insert(
        "x-content-type-options",
        HeaderValue::from_static("nosniff"),
    );
    r.headers_mut().insert("content-security-policy",HeaderValue::from_static("default-src 'self'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; object-src 'none'; frame-ancestors 'self'; base-uri 'none'; form-action 'self'"));
    r
}
#[derive(Deserialize)]
struct Password {
    password: String,
}
async fn unlock(
    State(state): State<ServerState>,
    AxumPath(id): AxumPath<String>,
    Form(input): Form<Password>,
) -> Response {
    sleep(Duration::from_millis(450)).await;
    let s = state.manager.inner.lock();
    if !bool::from(
        input
            .password
            .as_bytes()
            .ct_eq(s.options.password.as_bytes()),
    ) {
        return html_response(
            StatusCode::UNAUTHORIZED,
            super::hosted_page::login(&format!("/{id}/unlock"), true),
        );
    }
    let secure = if s.options.lan { "" } else { "; Secure" };
    let mut r = axum::response::Redirect::to(&format!("/{id}/")).into_response();
    r.headers_mut().insert(
        header::SET_COOKIE,
        HeaderValue::from_str(&format!(
            "flux_{id}={}; Path=/{id}; HttpOnly; SameSite=Lax{secure}",
            s.auth
        ))
        .unwrap(),
    );
    r
}
async fn receipt(
    State(state): State<ServerState>,
    AxumPath((_, key)): AxumPath<(String, String)>,
) -> StatusCode {
    let mut s = state.manager.inner.lock();
    if let Some(d) = s
        .status
        .downloads
        .iter_mut()
        .find(|d| d.id == key && d.done)
    {
        d.confirmed = true;
        StatusCode::NO_CONTENT
    } else {
        StatusCode::NOT_FOUND
    }
}
async fn brand(AxumPath(name): AxumPath<String>) -> Response {
    macro_rules! asset {
        ($file:literal,$mime:literal) => {
            (
                [(header::CONTENT_TYPE, $mime)],
                &include_bytes!(concat!("../../../public/brand/", $file))[..],
            )
                .into_response()
        };
    }
    match name.as_str() {
        "gato.svg" => asset!("gato.svg", "image/svg+xml"),
        "mascot.svg" => asset!("mascot.svg", "image/svg+xml"),
        "title.woff2" => asset!("title.woff2", "font/woff2"),
        "mono.woff2" => asset!("mono.woff2", "font/woff2"),
        "glxv.css" => asset!("glxv.css", "text/css"),
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}
fn router(session: TunnelManager) -> Router {
    let state = ServerState { manager: session };
    Router::new()
        .route("/:share_id", get(index_handler))
        .route("/:share_id/", get(index_handler))
        .route("/:share_id/download/:id", get(download_handler))
        .route("/:share_id/preview/:id", get(preview_handler))
        .route("/:share_id/preview/:id/raw", get(raw_preview_handler))
        .route("/:share_id/unlock", post(unlock))
        .route("/:share_id/receipt/:key", post(receipt))
        .layer(axum::extract::DefaultBodyLimit::max(2048))
        .route_layer(middleware::from_fn_with_state(state.clone(), gate))
        .route("/brand/:name", get(brand))
        .route("/health", get(|| async { Html("fluxshare-3-ready") }))
        .with_state(state)
}

#[derive(Default, Clone)]
pub struct Host(Arc<Mutex<TunnelManager>>);
impl Host {
    pub fn wait_for_shutdown(&self) {
        for _ in 0..80 {
            if self.0.lock().inner.lock().share_id.is_none() {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    pub fn cancel(&self) {
        let current = self.0.lock();
        let mut s = current.inner.lock();
        s.closed = true;
        s.status.url = None;
    }
}
#[tauri::command]
pub fn tunnel_status(manager: tauri::State<'_, Host>) -> Status {
    manager.0.lock().inner.lock().status.clone()
}
#[tauri::command]
pub async fn stop_host(manager: tauri::State<'_, Host>) -> Result<(), String> {
    let session = manager.0.lock().clone();
    manager.cancel();
    for _ in 0..100 {
        if session.inner.lock().share_id.is_none() {
            return Ok(());
        }
        sleep(Duration::from_millis(30)).await;
    }
    Err("Demora ao encerrar o servidor".into())
}

fn private_address() -> Result<Ipv4Addr, String> {
    let socket = UdpSocket::bind("0.0.0.0:0").map_err(|e| e.to_string())?;
    // Only ask the OS for the default route. UDP connect sends no packets.
    socket
        .connect("1.1.1.1:80")
        .map_err(|_| "Sem rede local disponível")?;
    match socket.local_addr().map_err(|e| e.to_string())?.ip() {
        std::net::IpAddr::V4(ip) if ip.is_private() => Ok(ip),
        _ => Err("Nenhum IPv4 privado na rota padrão. Confira a rede ou a VPN.".into()),
    }
}

fn prepare(files: Vec<String>, options: Options) -> Result<TunnelManager, String> {
    if files.is_empty()
        || files.len() > 500
        || options.minutes > 525600
        || options.password.len() > 256
    {
        return Err("Seleção ou limites inválidos".into());
    }
    let session = TunnelManager::default();
    let mut s = session.inner.lock();
    for (i, path) in files.into_iter().enumerate() {
        let path = PathBuf::from(path);
        let meta = fs::metadata(&path).map_err(|e| e.to_string())?;
        if !meta.is_file() {
            return Err("Selecione um arquivo ou prepare a pasta em ZIP".into());
        }
        let name = path
            .file_name()
            .ok_or("Nome inválido")?
            .to_string_lossy()
            .into_owned();
        s.files.push(HostedFile {
            id: i as u64,
            path,
            name,
            size: meta.len(),
            modified_at_ms: metadata_modified_ms(&meta),
        });
    }
    s.options = options;
    s.auth = random_share_id();
    s.share_id = Some(random_share_id());
    s.status.id = random_share_id();
    s.phase("starting", "Preparando servidor");
    drop(s);
    Ok(session)
}
#[tauri::command]
pub async fn start_host(
    manager: tauri::State<'_, Host>,
    files: Vec<String>,
    options: Options,
) -> Result<Status, String> {
    let archives = super::import::take_archives(&files);
    let session = match prepare(files, options) {
        Ok(m) => m,
        Err(e) => {
            super::import::discard(archives);
            return Err(e);
        }
    };
    {
        let mut s = session.inner.lock();
        for f in &mut s.files {
            if archives.contains(&f.path) {
                if let Some((_, name)) = f.name.split_once('-') {
                    f.name = name.into()
                }
            }
        }
        s.archives = archives;
    }
    let status = session.inner.lock().status.clone();
    {
        let mut current = manager.0.lock();
        if current.inner.lock().share_id.is_some() {
            super::import::discard(std::mem::take(&mut session.inner.lock().archives));
            return Err("Já existe um compartilhamento ativo".into());
        }
        *current = session.clone();
    }
    tauri::async_runtime::spawn(supervise(session));
    Ok(status)
}
async fn supervise(session: TunnelManager) {
    let result = tokio::select! {
        result=run_server(session.clone())=>result,
        reason=async{
            loop{
                sleep(Duration::from_millis(75)).await;
                let s=session.inner.lock();
                if s.closed{break "Encerrado pelo remetente"}
                if s.expired(){break "Prazo encerrado"}
                if s.drain.is_some_and(|t|t.elapsed()>Duration::from_secs(6)){break "Limite de downloads atingido"}
            }
        }=>{session.inner.lock().phase("stopped",reason);Ok(())}
    };
    let mut s = session.inner.lock();
    s.closed = true;
    s.status.url = None;
    s.share_id = None;
    s.options.password.clear();
    s.auth.clear();
    for d in &mut s.status.downloads {
        d.active = false
    }
    if let Err(e) = result {
        s.phase("failed", &e);
        s.status.error = Some(e)
    }
    let archives = std::mem::take(&mut s.archives);
    drop(s);
    super::import::discard(archives);
}

async fn run_server(session: TunnelManager) -> Result<(), String> {
    let lan = session.inner.lock().options.lan;
    let ip = if lan {
        private_address()?
    } else {
        Ipv4Addr::LOCALHOST
    };
    let listener = tokio::net::TcpListener::bind((ip, 0))
        .await
        .map_err(|e| e.to_string())?;
    let origin = format!(
        "http://{}",
        listener.local_addr().map_err(|e| e.to_string())?
    );
    let client = reqwest::Client::builder()
        .redirect(Policy::none())
        .timeout(Duration::from_secs(5))
        .no_proxy()
        .build()
        .map_err(|e| e.to_string())?;
    let share = session.inner.lock().share_id.clone().unwrap();
    let router = router(session.clone());
    let publish = async {
        session
            .inner
            .lock()
            .phase("checking", "Verificando servidor local");
        check(&client, &origin, 5, &session).await?;
        if lan {
            session.inner.lock().open(format!("{origin}/{share}/"));
            return std::future::pending::<Result<(), String>>().await;
        }
        session
            .inner
            .lock()
            .phase("component", "Verificando cloudflared");
        let binary = super::distribution::cloudflared(|percent| {
            session.inner.lock().status.component_progress = Some(percent);
        })
        .await
        .map_err(|e| {
            tracing::warn!(?e, "cloudflared_setup");
            "Não foi possível preparar o cloudflared. Verifique a conexão ou use Rede local."
                .to_string()
        })?;
        session.inner.lock().status.component_progress = None;
        for attempt in 0..=1 {
            if attempt == 1 {
                let mut s = session.inner.lock();
                s.status.url = None;
                s.phase("connecting", "Reconectando ao Cloudflare");
            }
            let result = cloud(&client, &origin, &share, &session, &binary).await;
            if attempt == 1 {
                return result;
            }
            {
                let mut s = session.inner.lock();
                s.status.url = None;
                s.phase("connecting", "Conexão interrompida. Nova tentativa em 2 s");
            }
            sleep(Duration::from_secs(2)).await;
        }
        Ok(())
    };
    tokio::select! {
        result=async{axum::serve(listener,router).await}=>result.map_err(|e|e.to_string()),
        result=publish=>result
    }
}
async fn check(
    client: &reqwest::Client,
    base: &str,
    seconds: u64,
    session: &TunnelManager,
) -> Result<(), String> {
    let start = Instant::now();
    let mut last = String::new();
    loop {
        let reason = match client
            .get(format!("{}/health", base.trim_end_matches('/')))
            .send()
            .await
        {
            Ok(r) => {
                let status = r.status();
                if status.is_success() && r.text().await.is_ok_and(|s| s == "fluxshare-3-ready") {
                    return Ok(());
                }
                format!("Verificação HTTP {status}")
            }
            Err(e) => {
                let mut cause: &dyn std::error::Error = &e;
                while let Some(inner) = cause.source() {
                    cause = inner;
                }
                format!("Falha ao verificar · {cause}")
            }
        };
        if last != reason {
            let mut state = session.inner.lock();
            if state.status.logs.len() >= 80 {
                state.status.logs.remove(0);
            }
            state.status.logs.push(format!("{} {reason}", now_ms()));
            last = reason;
        }
        if start.elapsed() > Duration::from_secs(seconds) {
            return Err("Não foi possível verificar o link. Confira a conexão.".into());
        }
        sleep(Duration::from_millis(800)).await;
    }
}

// A new Quick Tunnel can temporarily return NXDOMAIN, cached for up to a minute.
// Only verify this session's generated Cloudflare origin. Keep TLS validation and
// the system DNS configuration unchanged. Never send the share path to DNS.
async fn public_probe(
    client: &reqwest::Client,
    base: &str,
    session: &TunnelManager,
) -> Option<reqwest::Client> {
    let url = url::Url::parse(base).ok()?;
    let host = url.host_str()?;
    if !host.ends_with(".trycloudflare.com") || url.scheme() != "https" {
        return None;
    }
    if tokio::net::lookup_host((host, 443))
        .await
        .is_ok_and(|mut it| it.next().is_some())
    {
        return None;
    }
    session
        .inner
        .lock()
        .phase("dns", "Aguardando a publicação do endereço no DNS");
    for delay in [2, 3, 5, 8, 10, 12, 12, 14] {
        sleep(Duration::from_secs(delay)).await;
        if tokio::net::lookup_host((host, 443))
            .await
            .is_ok_and(|mut it| it.next().is_some())
        {
            return None;
        }
        let result = client
            .get("https://cloudflare-dns.com/dns-query")
            .query(&[("name", host), ("type", "A")])
            .header("accept", "application/dns-json")
            .send()
            .await
            .ok()?
            .text()
            .await
            .ok()?;
        let json: serde_json::Value = serde_json::from_str(&result).ok()?;
        let Some(records) = json["Answer"].as_array() else {
            continue;
        };
        let ips: Vec<_> = records
            .iter()
            .filter(|r| {
                r["type"] == 1
                    && r["name"]
                        .as_str()
                        .is_some_and(|n| n.trim_end_matches('.') == host)
            })
            .filter_map(|r| r["data"].as_str()?.parse::<Ipv4Addr>().ok())
            .filter(|ip| {
                !(ip.is_private()
                    || ip.is_loopback()
                    || ip.is_link_local()
                    || ip.is_unspecified()
                    || ip.is_multicast()
                    || ip.is_broadcast())
            })
            .map(|ip| std::net::SocketAddr::from((ip, 443)))
            .collect();
        if !ips.is_empty() {
            let verified = reqwest::Client::builder()
                .redirect(Policy::none())
                .timeout(Duration::from_secs(6))
                .no_proxy()
                .resolve_to_addrs(host, &ips)
                .build()
                .ok()?;
            session.inner.lock().status.dns_notice = true;
            return Some(verified);
        }
    }
    None
}
async fn cloud(
    client: &reqwest::Client,
    origin: &str,
    share: &str,
    session: &TunnelManager,
    binary: &std::path::Path,
) -> Result<(), String> {
    session
        .inner
        .lock()
        .phase("connecting", "Iniciando cloudflared");
    let mut cmd = tokio::process::Command::new(binary);
    #[cfg(windows)]
    cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW on every launch, including reconnects.
    let mut child = cmd
        .args(["tunnel", "--no-autoupdate", "--url", origin])
        .kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut lines = BufReader::new(child.stderr.take().unwrap()).lines();
    let read_url = async {
        while let Some(line) = lines.next_line().await.map_err(|e| e.to_string())? {
            if let Some(base) = extract_url(&line).filter(|s| s.starts_with("https://")) {
                return Ok::<_, String>(base);
            }
        }
        Err("Cloudflare encerrou antes de criar o endereço".into())
    };
    let base = tokio::time::timeout(Duration::from_secs(30), read_url)
        .await
        .map_err(|_| "Tempo esgotado ao criar túnel")??;
    session
        .inner
        .lock()
        .phase("checking", &format!("Verificando {base}health"));
    let monitor = async {
        session.inner.lock().status.dns_notice = false;
        // Avoid priming a negative DNS cache immediately after reserving the URL.
        sleep(Duration::from_secs(3)).await;
        let probe = public_probe(client, &base, session).await;
        session
            .inner
            .lock()
            .phase("checking", "Verificando o servidor pelo túnel HTTPS");
        let verified_client = probe.as_ref().unwrap_or(client);
        check(verified_client, &base, 70, session).await?;
        session
            .inner
            .lock()
            .open(format!("{}/{share}/", base.trim_end_matches('/')));
        let mut monitor_at = tokio::time::Instant::now() + Duration::from_secs(30);
        loop {
            // The public URL can be available before this machine's DNS cache
            // expires. Test the same health endpoint using the system resolver.
            let waiting = session.inner.lock().status.dns_notice;
            tokio::select! {
                _ = tokio::time::sleep_until(monitor_at) => {
                    check(verified_client,&base,12,session).await?;
                    monitor_at=tokio::time::Instant::now()+Duration::from_secs(30);
                }
                _ = sleep(Duration::from_secs(6)), if waiting => {
                    if let Ok(r)=client.get(format!("{}/health",base.trim_end_matches('/'))).send().await {
                        if r.status().is_success() && r.text().await.is_ok_and(|body|body=="fluxshare-3-ready"){
                            session.inner.lock().status.dns_notice=false;
                        }
                    }
                }
            }
        }
    };
    tokio::select! {
        result=monitor=>result,
        _=async{while let Ok(Some(line))=lines.next_line().await{
         if line.contains(" ERR ")||line.contains("Registered tunnel connection"){
            let msg=if line.contains("Registered tunnel connection"){"Cloudflare conectado"}else if line.contains("quic"){"Falha de transporte UDP"}else{"Falha de conexão no cloudflared"};
            let mut state=session.inner.lock();if state.status.logs.len()<80{state.status.logs.push(format!("{} {msg}",now_ms()));}
         }
        }}=>Err("Cloudflared encerrou".into()),
        result=child.wait()=>Err(format!("Cloudflared interrompido ({result:?})"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::Client;
    use tokio::net::TcpListener;

    async fn fixture(options: Options) -> (tempfile::TempDir, TunnelManager, String, Client) {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("oi.txt");
        fs::write(&path, b"abcdef").unwrap();
        let m = prepare(vec![path.to_string_lossy().into()], options).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!(
            "http://{}/{}",
            listener.local_addr().unwrap(),
            m.inner.lock().share_id.as_ref().unwrap()
        );
        let app = router(m.clone());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (
            temp,
            m,
            url,
            Client::builder()
                .no_proxy()
                .redirect(Policy::none())
                .build()
                .unwrap(),
        )
    }
    #[cfg(windows)]
    #[tokio::test]
    #[ignore = "Creates a short public Quick Tunnel for a synthetic test file only"]
    async fn cloud_smoke() {
        let root = std::env::var_os("FLUXSHARE_DATA_DIR").expect("Use isolated test data");
        let temp = tempfile::tempdir_in(root).unwrap();
        let path = temp.path().join("demo.txt");
        let sample = b"FluxShare test 3.1";
        fs::write(&path, sample).unwrap();
        let session = prepare(
            vec![path.to_string_lossy().into()],
            Options {
                minutes: 3,
                ..Default::default()
            },
        )
        .unwrap();
        let task = tokio::spawn(supervise(session.clone()));
        let download = async {
            let mut last = String::new();
            let link = loop {
                let status = session.inner.lock().status.clone();
                if last != status.phase {
                    last = status.phase;
                    eprintln!("phase: {last}");
                }
                if let Some(err) = status.error {
                    panic!("{err}")
                }
                if let Some(url) = status.url {
                    break url;
                }
                sleep(Duration::from_millis(100)).await;
            };
            let client = Client::builder()
                .no_proxy()
                .timeout(Duration::from_secs(15))
                .build()
                .unwrap();
            let hostname = url::Url::parse(&link)
                .unwrap()
                .host_str()
                .unwrap()
                .to_string();
            let start = Instant::now();
            let mut client = client;
            let mut fallback = false;
            for attempt in 0..=30 {
                if attempt == 24 {
                    eprintln!("Trying Cloudflare DNS while retaining TLS verification");
                    if let Some(resolved) =
                        public_probe(&client, &link, &TunnelManager::default()).await
                    {
                        client = resolved;
                        fallback = true;
                    }
                }
                match client.get(&link).send().await {
                    Ok(r) if r.status() == 200 => {
                        assert!(r.text().await.unwrap().contains("demo.txt"));
                        break;
                    }
                    Ok(r) => eprintln!("Page status {}", r.status()),
                    Err(e) => eprintln!(
                        "Page connection error {}, DNS resolved: {}",
                        e.is_connect(),
                        tokio::net::lookup_host((hostname.as_str(), 443))
                            .await
                            .is_ok()
                    ),
                }
                sleep(Duration::from_secs(3)).await;
            }
            eprintln!("Page probe elapsed {:?}", start.elapsed());
            let r = client
                .get(format!("{link}download/0"))
                .send()
                .await
                .map_err(|e| e.without_url())
                .unwrap();
            assert_eq!(r.status(), 200);
            assert_eq!(r.bytes().await.unwrap().as_ref(), sample);
            assert!(session.inner.lock().status.views > 0);
            if !fallback {
                for _ in 0..15 {
                    if !session.inner.lock().status.dns_notice {
                        break;
                    }
                    sleep(Duration::from_secs(1)).await;
                }
                assert!(!session.inner.lock().status.dns_notice);
            }
            assert_eq!(session.inner.lock().status.completed, 1);
        };
        let outcome = tokio::time::timeout(Duration::from_secs(240), download).await;
        session.inner.lock().closed = true;
        task.await.unwrap();
        outcome.unwrap();
    }

    #[cfg(windows)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 3)]
    #[ignore = "Requires FLUXSHARE_TEST_DIR and 100 GB free for a loopback transfer"]
    async fn large_transfer_from_test_directory() {
        use sha2::{Digest, Sha256};
        use std::io::Write;
        const SIZE: u64 = 100_000_000_000;
        let dir = tempfile::Builder::new()
            .prefix("FluxShare-QA-")
            .tempdir_in(std::env::var_os("FLUXSHARE_TEST_DIR").expect("Set FLUXSHARE_TEST_DIR"))
            .unwrap();
        let path = dir.path().join("transfer.bin");
        let mut file = fs::File::create_new(&path).unwrap();
        let mut block = vec![0u8; 4_000_000];
        rand::RngCore::fill_bytes(&mut rand::thread_rng(), &mut block);
        let start = std::time::Instant::now();
        let mut expected = Sha256::new();
        for n in 0..SIZE / block.len() as u64 {
            block[..8].copy_from_slice(&n.to_le_bytes());
            file.write_all(&block).unwrap();
            expected.update(&block);
            if (n + 1) % 2500 == 0 {
                eprintln!("Wrote {} GB in {:?}", (n + 1) / 250, start.elapsed());
            }
        }
        file.sync_all().unwrap();
        drop(file);
        let m = prepare(
            vec![path.to_string_lossy().into()],
            Options {
                limit: 1,
                ..Default::default()
            },
        )
        .unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let link = format!(
            "http://{}/{}/download/0?ticket=largefiletest123456",
            listener.local_addr().unwrap(),
            m.inner.lock().share_id.as_ref().unwrap()
        );
        let app = router(m.clone());
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let start = std::time::Instant::now();
        let mut received = Sha256::new();
        let mut total = 0u64;
        let mut milestone = 10_000_000_000u64;
        for offset in [0, SIZE / 2] {
            let client = Client::builder().no_proxy().build().unwrap();
            let mut r = client
                .get(&link)
                .header("Range", format!("bytes={offset}-{}", offset + SIZE / 2 - 1))
                .send()
                .await
                .unwrap();
            assert_eq!(r.status(), 206);
            assert_eq!(r.content_length(), Some(SIZE / 2));
            while let Some(data) = r.chunk().await.unwrap() {
                total += data.len() as u64;
                received.update(&data);
                if total >= milestone {
                    eprintln!("HTTP received {total} bytes in {:?}", start.elapsed());
                    milestone += 10_000_000_000;
                }
            }
            assert_eq!(total, offset + SIZE / 2);
            let guard = m.inner.lock();
            assert_eq!(guard.status.completed, if total == SIZE { 1 } else { 0 });
            assert_eq!(guard.status.downloads[0].bytes, total);
        }
        assert_eq!(received.finalize(), expected.finalize());
        eprintln!("SHA-256 matched for {total} bytes");
        server.abort();
        let _ = server.await;
        dir.close().unwrap();
    }
    #[tokio::test]
    async fn views_preview_head_ranges_and_receipt() {
        let (_tmp, m, url, c) = fixture(Options {
            limit: 1,
            ..Default::default()
        })
        .await;
        assert_eq!(
            c.get(format!("{url}/preview/0"))
                .send()
                .await
                .unwrap()
                .status(),
            404
        );
        let link = format!("{url}/download/0?ticket=abcdefghijklmnop");
        assert_eq!(c.get(&url).send().await.unwrap().status(), 200);
        assert_eq!(c.head(&link).send().await.unwrap().status(), 200);
        assert_eq!(m.inner.lock().status.views, 1);
        assert_eq!(m.inner.lock().status.completed, 0);
        let r = c
            .get(&link)
            .header("Range", "bytes=0-2")
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 206);
        assert_eq!(r.text().await.unwrap(), "abc");
        assert_eq!(m.inner.lock().status.downloads[0].bytes, 3);
        assert_eq!(
            c.get(&link)
                .header("Range", "bytes=1-3")
                .send()
                .await
                .unwrap()
                .text()
                .await
                .unwrap(),
            "bcd"
        );
        assert_eq!(m.inner.lock().status.downloads[0].bytes, 4);
        assert_eq!(
            c.get(&link)
                .header("Range", "bytes=-2")
                .send()
                .await
                .unwrap()
                .text()
                .await
                .unwrap(),
            "ef"
        );
        assert_eq!(m.inner.lock().status.completed, 1);
        assert_eq!(m.inner.lock().status.traffic, 8);
        assert_eq!(c.get(&link).send().await.unwrap().status(), 410);
        assert_eq!(
            c.post(format!("{url}/receipt/0-abcdefghijklmnop"))
                .send()
                .await
                .unwrap()
                .status(),
            204
        );
        assert!(m.inner.lock().status.downloads[0].confirmed);
    }
    #[tokio::test]
    async fn password_covers_download_and_preview_and_expires() {
        let (_tmp, m, url, c) = fixture(Options {
            password: "senha+".into(),
            lan: true,
            ..Default::default()
        })
        .await;
        for path in ["/", "/preview/0", "/download/0", "/preview/0/raw"] {
            assert_eq!(
                c.get(format!("{url}{path}")).send().await.unwrap().status(),
                401
            );
        }
        let res = c
            .post(format!("{url}/unlock"))
            .form(&[("password", "senha+")])
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), 303);
        let cookie = res.headers()["set-cookie"]
            .to_str()
            .unwrap()
            .split(';')
            .next()
            .unwrap();
        assert_eq!(
            c.get(format!("{url}/preview/0"))
                .header("cookie", cookie)
                .send()
                .await
                .unwrap()
                .status(),
            200
        );
        assert_eq!(m.inner.lock().status.completed, 0);
        m.inner.lock().status.expires = now_ms() - 1;
        assert_eq!(
            c.get(&url)
                .header("cookie", cookie)
                .send()
                .await
                .unwrap()
                .status(),
            404
        );
    }
    #[tokio::test]
    async fn invalid_ranges_and_changed_sources() {
        let (tmp, _, url, c) = fixture(Options::default()).await;
        let link = format!("{url}/download/0");
        assert_eq!(
            c.get(&link)
                .header("Range", "bytes=30-")
                .send()
                .await
                .unwrap()
                .status(),
            416
        );
        fs::write(tmp.path().join("oi.txt"), "alterado").unwrap();
        assert_eq!(c.get(&link).send().await.unwrap().status(), 410);
    }
    #[tokio::test]
    async fn upload_budget_and_concurrent_limit() {
        let (tmp, m, url, c) = fixture(Options {
            limit: 1,
            kib: 1,
            ..Default::default()
        })
        .await;
        let mut file = m.inner.lock().files[0].clone();
        fs::write(tmp.path().join("oi.txt"), vec![1; 1024]).unwrap();
        file.size = 1024;
        file.modified_at_ms = metadata_modified_ms(&fs::metadata(&file.path).unwrap());
        m.inner.lock().files[0] = file;
        let link = format!("{url}/download/0");
        let start = Instant::now();
        let r = c.get(&link).send().await.unwrap();
        assert_eq!(c.get(&link).send().await.unwrap().status(), 429);
        assert_eq!(r.bytes().await.unwrap().len(), 1024);
        assert!(start.elapsed() >= Duration::from_millis(950));
    }
    #[tokio::test]
    async fn empty_files_complete_once() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("empty");
        fs::write(&path, []).unwrap();
        let session = prepare(vec![path.to_string_lossy().into()], Options::default()).unwrap();
        let file = session.inner.lock().files[0].clone();
        serve_hosted_file(
            file,
            HeaderMap::new(),
            FileDisposition::Attachment,
            session.clone(),
            axum::http::Method::GET,
        )
        .await
        .unwrap();
        assert_eq!(session.inner.lock().status.completed, 1);
    }
    #[test]
    fn timer_is_not_reset_on_reconnect() {
        let mut s = TunnelState::default();
        s.options.minutes = 1;
        s.open("a".into());
        let first = s.status.expires;
        assert!(first >= now_ms() + 59000);
        s.status.expires -= 1000;
        s.open("b".into());
        assert_eq!(s.status.expires, first - 1000);
        s.status.expires = now_ms();
        assert!(s.expired())
    }
    #[test]
    fn url_parsing() {
        assert!(extract_url("https://example.org").is_none());
        assert!(extract_url(" INF | https://demo.trycloudflare.com |").is_some());
    }
}
