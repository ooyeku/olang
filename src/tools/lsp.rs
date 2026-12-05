//! `olang lsp` — the language server, speaking LSP over stdio.
//!
//! Everything is built on machinery the compiler already has, and the
//! documentation the editor shows is the same registry `:help` and the
//! book speak from:
//! - Diagnostics on open/change: parse errors, analyzer warnings,
//!   provable annotation violations — expansion-aware for macro files,
//!   with positions mapped back to the buffer.
//! - Completions, context-aware: after `mod.` the module's functions
//!   (with signatures and docs from the help registry); otherwise
//!   keywords, globals, modules, and this file's declarations.
//! - Hover for every documented name: builtins and stdlib functions
//!   from the help registry; user declarations (including `share`)
//!   with their real signature, the checker's type knowledge, and the
//!   author's `///` doc block — the editor speaks with the same voice
//!   as `:help`, which reads the identical convention.
//! - Go to definition (local and cross-module), references, rename,
//!   document highlight, document symbols (the outline), and signature
//!   help with active-parameter tracking.
//! - Whole-document formatting through the `olang fmt` engine.
//!
//! Positions cross the wire in UTF-16 code units — the protocol's
//! default — and are converted at every boundary, so a `π` or an emoji
//! earlier in a line never shifts a range. Internally everything is
//! character-indexed.
//!
//! The server is intentionally stateless beyond an open-document map:
//! every edit re-parses whole files (olang files are small; the parser
//! is fast), which keeps correctness trivial.

use std::collections::HashMap;
use std::error::Error;

use lsp_server::{Connection, Message, Request, RequestId, Response};
use lsp_types::notification::{
    DidChangeTextDocument, DidCloseTextDocument, DidOpenTextDocument, Notification as _,
    PublishDiagnostics,
};
use lsp_types::request::{Completion, Formatting, Request as _};
use lsp_types::{
    CompletionItem, CompletionItemKind, CompletionOptions, CompletionResponse, Diagnostic,
    DiagnosticSeverity, InitializeParams, OneOf, Position, PublishDiagnosticsParams, Range,
    ServerCapabilities, TextDocumentSyncCapability, TextDocumentSyncKind, TextEdit, Url as Uri,
};

use crate::analyze::Analyzer;
use crate::parser::{ParseError, Parser as OlangParser};

/// The fifteen reserved words, the eight contextual declaration words,
/// and the position-contextual particles — the language.md appendix,
/// exactly. `async`/`await`/`try`/`catch` sat in this list long after
/// they left the language, so the editor was completing keywords that
/// error; a test now diffs this list against the appendix's.
const KEYWORDS: &[&str] = &[
    // reserved
    "fn", "let", "if", "else", "match", "for", "while", "loop", "break", "continue", "return",
    "true", "false", "struct", "enum", // contextual declaration words
    "share", "error", "test", "type", "trait", "impl", "use", "meta",
    // position-contextual
    "mut", "par", "in", "spawn", "self",
];

/// Always-in-scope native modules, plus the embedded olang packages
/// (which need a `use` first — their completion detail says so).
const MODULES: &[&str] = &[
    "str",
    "col",
    "math",
    "json",
    "toml",
    "csv",
    "re",
    "dates",
    "time",
    "random",
    "sim",
    "crypto",
    "base64",
    "bytes",
    "fs",
    "os",
    "http",
    "db",
    "testing",
    "ods",
    "stats",
    "plot",
    "learn",
    "mat",
    "cell",
    "chan",
    "task",
    "proc",
    "pty",
    "vt",
    "tty",
    "gui",
    "caps",
    "meta",
    "bigint",
    "collections",
];
const USE_MODULES: &[&str] = &[
    "cli", "term", "ui", "viz", "dash", "colx", "mathx", "ml", "peg",
];

#[path = "lsp_notebook.rs"]
mod notebook;

/// What a request reads of document `uri`: its text (a notebook's
/// program, its cells on the file's lines) and the notebook when it is
/// one.
fn read_doc<'a>(
    docs: &'a HashMap<Uri, String>,
    uri: &Uri,
) -> (std::borrow::Cow<'a, str>, Option<notebook::Notebook>) {
    let text = docs.get(uri).map(String::as_str).unwrap_or("");
    if notebook::is_notebook(uri) {
        let nb = notebook::read(text);
        (std::borrow::Cow::Owned(nb.program.clone()), Some(nb))
    } else {
        (std::borrow::Cow::Borrowed(text), None)
    }
}

/// A position of the file as the program's (a notebook's: `None` outside
/// its cells and params).
fn pos_in(nb: &Option<notebook::Notebook>, p: Position) -> Option<Position> {
    match nb {
        Some(n) => n.pos_in(p),
        None => Some(p),
    }
}

/// A range of the program as the file's (a notebook's: `None` for what
/// the file does not hold).
fn range_out(nb: &Option<notebook::Notebook>, r: Range) -> Option<Range> {
    match nb {
        Some(n) => n.range_out(r),
        None => Some(r),
    }
}

/// The one help registry, built once: the same entries `:help` renders.
fn help() -> &'static crate::help::HelpSystem {
    static HELP: std::sync::OnceLock<crate::help::HelpSystem> = std::sync::OnceLock::new();
    HELP.get_or_init(crate::help::HelpSystem::new)
}

// ── UTF-16 boundary layer ───────────────────────────────────────────
// The protocol's positions are UTF-16 code units; the server's internal
// coordinates are character indices. Convert exactly at the wire.

/// Character index for a UTF-16 column on `line`, clamped to its end.
fn utf16_to_char_col(line: &str, utf16: u32) -> usize {
    let mut units = 0u32;
    for (i, ch) in line.chars().enumerate() {
        if units >= utf16 {
            return i;
        }
        units += ch.len_utf16() as u32;
    }
    line.chars().count()
}

/// UTF-16 column for a character index on `line`.
fn char_to_utf16_col(line: &str, chars: usize) -> u32 {
    line.chars().take(chars).map(|c| c.len_utf16() as u32).sum()
}

/// A wire Range on one line of `text`, from character columns.
fn utf16_range(text: &str, line: u32, start_char: usize, end_char: usize) -> Range {
    let l = text.lines().nth(line as usize).unwrap_or("");
    line_range(l, line, start_char, end_char)
}

/// A wire Range on `line` (its text `l`), from character columns: what a
/// caller that holds the line (or the lines) uses — `utf16_range` walks
/// the text from its top to find it, once a range.
fn line_range(l: &str, line: u32, start_char: usize, end_char: usize) -> Range {
    Range::new(
        Position::new(line, char_to_utf16_col(l, start_char)),
        Position::new(line, char_to_utf16_col(l, end_char)),
    )
}

pub fn run() -> Result<(), Box<dyn Error + Sync + Send>> {
    // One project, many files, checked on every keystroke: keep each
    // imported module's parse (keyed by its source, so an edit re-parses).
    crate::expand::keep_module_parses(true);
    // stdout is the protocol: nothing evaluated here prints onto it
    crate::output::discard_output();
    let (connection, io_threads) = Connection::stdio();

    let capabilities = ServerCapabilities {
        // Incremental: an edit sends its range and its text, so a keystroke
        // in a 50,000-line file is a few bytes on the wire, not the file.
        text_document_sync: Some(TextDocumentSyncCapability::Kind(
            TextDocumentSyncKind::INCREMENTAL,
        )),
        semantic_tokens_provider: Some(
            lsp_types::SemanticTokensServerCapabilities::SemanticTokensOptions(
                lsp_types::SemanticTokensOptions {
                    legend: lsp_types::SemanticTokensLegend {
                        token_types: super::semantic::TOKEN_TYPES
                            .iter()
                            .map(|t| lsp_types::SemanticTokenType::new(t))
                            .collect(),
                        token_modifiers: super::semantic::TOKEN_MODIFIERS
                            .iter()
                            .map(|t| lsp_types::SemanticTokenModifier::new(t))
                            .collect(),
                    },
                    full: Some(lsp_types::SemanticTokensFullOptions::Bool(true)),
                    range: Some(true),
                    ..Default::default()
                },
            ),
        ),
        completion_provider: Some(CompletionOptions {
            trigger_characters: Some(vec![".".to_string()]),
            ..Default::default()
        }),
        document_formatting_provider: Some(OneOf::Left(true)),
        hover_provider: Some(lsp_types::HoverProviderCapability::Simple(true)),
        definition_provider: Some(OneOf::Left(true)),
        document_symbol_provider: Some(OneOf::Left(true)),
        references_provider: Some(OneOf::Left(true)),
        document_highlight_provider: Some(OneOf::Left(true)),
        // a client may ask first what a rename at a place would rename
        rename_provider: Some(OneOf::Right(lsp_types::RenameOptions {
            prepare_provider: Some(true),
            work_done_progress_options: Default::default(),
        })),
        inlay_hint_provider: Some(OneOf::Left(true)),
        code_action_provider: Some(lsp_types::CodeActionProviderCapability::Simple(true)),
        workspace_symbol_provider: Some(OneOf::Left(true)),
        signature_help_provider: Some(lsp_types::SignatureHelpOptions {
            trigger_characters: Some(vec!["(".to_string(), ",".to_string()]),
            retrigger_characters: None,
            work_done_progress_options: Default::default(),
        }),
        // A file renamed, moved or deleted by the editor (an editor's
        // Rename and Move to Trash): the open documents re-keyed and every
        // one re-checked, so an importer's problem follows the file.
        workspace: Some(lsp_types::WorkspaceServerCapabilities {
            workspace_folders: None,
            file_operations: Some(lsp_types::WorkspaceFileOperationsServerCapabilities {
                did_rename: Some(file_operation_filters()),
                did_delete: Some(file_operation_filters()),
                ..Default::default()
            }),
        }),
        ..Default::default()
    };
    let init_params = connection.initialize(serde_json::to_value(capabilities)?)?;
    let init: InitializeParams = serde_json::from_value(init_params)?;
    #[allow(deprecated)]
    let root: Option<std::path::PathBuf> = init
        .workspace_folders
        .as_ref()
        .and_then(|f| f.first())
        .and_then(|f| f.uri.to_file_path().ok())
        .or_else(|| init.root_uri.as_ref().and_then(|u| u.to_file_path().ok()));

    main_loop(&connection, root)?;
    // The writer thread ends only when the sender side drops; drop the
    // connection before joining or the join never returns.
    drop(connection);
    io_threads.join()?;
    Ok(())
}

fn main_loop(
    connection: &Connection,
    root: Option<std::path::PathBuf>,
) -> Result<(), Box<dyn Error + Sync + Send>> {
    // Open documents: uri -> current text.
    let mut docs: HashMap<Uri, String> = HashMap::new();
    // Documents edited since their diagnostics were last published: they
    // are checked once the client goes quiet (a burst of keystrokes is
    // checked once, and a request typed after an edit — a completion — is
    // answered before the check, not behind it).
    let mut stale: Vec<Uri> = Vec::new();

    loop {
        let msg = if stale.is_empty() {
            match connection.receiver.recv() {
                Ok(m) => m,
                Err(_) => break,
            }
        } else {
            match connection
                .receiver
                .recv_timeout(std::time::Duration::from_millis(DIAGNOSTICS_QUIET_MS))
            {
                Ok(m) => m,
                Err(crossbeam_channel::RecvTimeoutError::Timeout) => {
                    for uri in std::mem::take(&mut stale) {
                        if let Some(text) = docs.get(&uri) {
                            publish(connection, &uri, text)?;
                        }
                    }
                    continue;
                }
                Err(_) => break,
            }
        };
        match msg {
            Message::Request(req) => {
                if connection.handle_shutdown(&req)? {
                    return Ok(());
                }
                // a request the server cannot read (its params malformed)
                // is answered with an error, never the server's end
                let id = req.id.clone();
                let method = req.method.clone();
                // a request whose answer panics is answered with an error:
                // the server goes on (it ended, and every answer with it,
                // until the editor started another)
                let answered = crate::contain::catch("olang lsp", || {
                    handle_request(connection, &docs, req, root.as_deref())
                })
                .unwrap_or_else(|e| Err(format!("{method} failed inside the server ({e})").into()));
                if let Err(e) = answered {
                    eprintln!("olang lsp: {method}: {e}");
                    let resp = Response::new_err(
                        id,
                        lsp_server::ErrorCode::InvalidParams as i32,
                        e.to_string(),
                    );
                    if connection.sender.send(Message::Response(resp)).is_err() {
                        return Ok(());
                    }
                }
            }
            Message::Notification(note) => match note.method.as_str() {
                DidOpenTextDocument::METHOD => {
                    let params: lsp_types::DidOpenTextDocumentParams =
                        match serde_json::from_value(note.params) {
                            Ok(p) => p,
                            // malformed: said, and the server goes on
                            Err(e) => {
                                eprintln!("olang lsp: {}: {e}", note.method);
                                continue;
                            }
                        };
                    let uri = params.text_document.uri;
                    let text = params.text_document.text;
                    note_buffer(&uri, Some(&text));
                    publish(connection, &uri, &text)?;
                    docs.insert(uri, text);
                }
                DidChangeTextDocument::METHOD => {
                    let params: lsp_types::DidChangeTextDocumentParams =
                        match serde_json::from_value(note.params) {
                            Ok(p) => p,
                            // malformed: said, and the server goes on
                            Err(e) => {
                                eprintln!("olang lsp: {}: {e}", note.method);
                                continue;
                            }
                        };
                    // Each change is a range and its text (or, with no
                    // range, the whole text), applied in order.
                    let uri = params.text_document.uri;
                    let mut text = docs.remove(&uri).unwrap_or_default();
                    for change in params.content_changes {
                        apply_change(&mut text, change);
                    }
                    note_buffer(&uri, Some(&text));
                    // An importer reads the open buffer (OL-398): the
                    // other open documents that may import this one are
                    // checked again with it, once the client is quiet.
                    for u in importers_of(&docs, &uri) {
                        if !stale.contains(&u) {
                            stale.push(u);
                        }
                    }
                    docs.insert(uri.clone(), text);
                    if !stale.contains(&uri) {
                        stale.push(uri);
                    }
                }
                DidCloseTextDocument::METHOD => {
                    let params: lsp_types::DidCloseTextDocumentParams =
                        match serde_json::from_value(note.params) {
                            Ok(p) => p,
                            // malformed: said, and the server goes on
                            Err(e) => {
                                eprintln!("olang lsp: {}: {e}", note.method);
                                continue;
                            }
                        };
                    docs.remove(&params.text_document.uri);
                    note_buffer(&params.text_document.uri, None);
                    // closed unsaved, its importers read the disk again
                    for u in importers_of(&docs, &params.text_document.uri) {
                        if !stale.contains(&u) {
                            stale.push(u);
                        }
                    }
                    stale.retain(|u| u != &params.text_document.uri);
                    // Clear diagnostics for closed files.
                    send_diagnostics(connection, params.text_document.uri, Vec::new())?;
                }
                // A file saved: every other open document is checked again
                // once the client is quiet. An importer already read the
                // module's open buffer; the save is a change of the disk
                // under every file that is not open.
                "textDocument/didSave" => {
                    if let Ok(p) =
                        serde_json::from_value::<lsp_types::DidSaveTextDocumentParams>(note.params)
                    {
                        for u in docs.keys() {
                            if *u != p.text_document.uri && !stale.contains(u) {
                                stale.push(u.clone());
                            }
                        }
                    }
                }
                "workspace/didRenameFiles" => {
                    let params: lsp_types::RenameFilesParams =
                        match serde_json::from_value(note.params) {
                            Ok(p) => p,
                            Err(e) => {
                                eprintln!("olang lsp: {}: {e}", note.method);
                                continue;
                            }
                        };
                    for f in &params.files {
                        for (old, new) in renamed_docs(&docs, &f.old_uri, &f.new_uri) {
                            note_buffer(&old, None);
                            if let Some(text) = docs.remove(&old) {
                                note_buffer(&new, Some(&text));
                                docs.insert(new.clone(), text);
                            }
                            stale.retain(|u| u != &old);
                            send_diagnostics(connection, old, Vec::new())?;
                        }
                        forget_parses(&f.old_uri);
                    }
                    // every open document again: an importer of the old
                    // path (or the new) has a different answer now
                    stale.clear();
                    for (uri, text) in &docs {
                        publish(connection, uri, text)?;
                    }
                }
                "workspace/didDeleteFiles" => {
                    let params: lsp_types::DeleteFilesParams =
                        match serde_json::from_value(note.params) {
                            Ok(p) => p,
                            Err(e) => {
                                eprintln!("olang lsp: {}: {e}", note.method);
                                continue;
                            }
                        };
                    for f in &params.files {
                        forget_parses(&f.uri);
                        if let Ok(u) = Uri::parse(&f.uri)
                            && let Ok(path) = u.to_file_path()
                        {
                            crate::tools::forget_open_buffers(&path);
                        }
                    }
                    stale.clear();
                    for (uri, text) in &docs {
                        publish(connection, uri, text)?;
                    }
                }
                _ => {}
            },
            Message::Response(_) => {}
        }
    }
    Ok(())
}

/// The `did_rename` / `did_delete` registrations: olang files and the
/// folders that may hold them.
fn file_operation_filters() -> lsp_types::FileOperationRegistrationOptions {
    let filter = |glob: &str, kind| lsp_types::FileOperationFilter {
        scheme: Some("file".to_string()),
        pattern: lsp_types::FileOperationPattern {
            glob: glob.to_string(),
            matches: Some(kind),
            options: None,
        },
    };
    lsp_types::FileOperationRegistrationOptions {
        filters: vec![
            filter("**/*.ol", lsp_types::FileOperationPatternKind::File),
            filter("**/*.olmd", lsp_types::FileOperationPatternKind::File),
            filter("**", lsp_types::FileOperationPatternKind::Folder),
        ],
    }
}

/// The open documents a rename of `old` to `new` moves, each with its new
/// URI: the file itself, or every document under a folder renamed.
fn renamed_docs(docs: &HashMap<Uri, String>, old: &str, new: &str) -> Vec<(Uri, Uri)> {
    let old = old.trim_end_matches('/');
    let new = new.trim_end_matches('/');
    let mut out = Vec::new();
    for uri in docs.keys() {
        let u = uri.as_str();
        let moved = if u == old {
            Some(new.to_string())
        } else {
            u.strip_prefix(old)
                .filter(|rest| rest.starts_with('/'))
                .map(|rest| format!("{new}{rest}"))
        };
        if let Some(m) = moved
            && let Ok(m) = Uri::parse(&m)
        {
            out.push((uri.clone(), m));
        }
    }
    out
}

/// The editor's text of an open `.ol` document is what its importers read
/// of it (`crate::tools::read_source`); `None` when it closes.
fn note_buffer(uri: &Uri, text: Option<&str>) {
    if let Ok(path) = uri.to_file_path()
        && path.extension().is_some_and(|e| e == "ol")
    {
        crate::tools::set_open_buffer(&path, text);
    }
}

/// The other open documents that may import `uri`: those whose text names
/// its module (its file's stem, or its folder's for an `index.ol`) as a
/// word. A check of each is the cost of one edit, so a file that cannot
/// name it is left alone.
fn importers_of(docs: &HashMap<Uri, String>, uri: &Uri) -> Vec<Uri> {
    let Ok(path) = uri.to_file_path() else {
        return Vec::new();
    };
    if !path.extension().is_some_and(|e| e == "ol") {
        return Vec::new();
    }
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    let name = if stem == "index" {
        path.parent()
            .and_then(|d| d.file_name())
            .and_then(|s| s.to_str())
            .unwrap_or("")
    } else {
        stem
    };
    if name.is_empty() {
        return Vec::new();
    }
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let names = |text: &str| {
        text.match_indices(name).any(|(at, _)| {
            !text[..at].chars().next_back().is_some_and(word)
                && !text[at + name.len()..].chars().next().is_some_and(word)
        })
    };
    docs.iter()
        .filter(|(u, t)| *u != uri && names(t))
        .map(|(u, _)| u.clone())
        .collect()
}

/// Forget the module parses kept for a path renamed or deleted (a file,
/// or everything under a folder).
fn forget_parses(uri: &str) {
    if let Ok(u) = Uri::parse(uri)
        && let Ok(path) = u.to_file_path()
    {
        crate::expand::forget_module_parses(&path);
    }
}

fn handle_request(
    connection: &Connection,
    docs: &HashMap<Uri, String>,
    req: Request,
    root: Option<&std::path::Path>,
) -> Result<(), Box<dyn Error + Sync + Send>> {
    match req.method.as_str() {
        Completion::METHOD => {
            let (id, params): (RequestId, lsp_types::CompletionParams) =
                req.extract(Completion::METHOD)?;
            let uri = params.text_document_position.text_document.uri.clone();
            let (text, nb) = read_doc(docs, &uri);
            let text = text.as_ref();
            let dir = doc_dir(&uri);
            // a notebook's prose, fences and front matter complete nothing
            let Some(position) = pos_in(&nb, params.text_document_position.position) else {
                respond(connection, id, &CompletionResponse::Array(Vec::new()))?;
                return Ok(());
            };
            // Inside a string where a column or a key is named (`sales["`,
            // `ods.select(sales, ["`, `map_get(t, "`): the fields the
            // program's literals give it, or a declared shape's keys;
            // inside any other string, nothing.
            let prefix = text_before(text, position);
            let quoted = crate::tools::fields::context(&prefix).filter(|c| c.quoted);
            let items = if in_line_comment(&prefix) {
                // a comment's words: nothing (keywords offered there, an
                // editor's Enter at the line's end took one)
                Vec::new()
            } else if let Some(ctx) = quoted {
                let data = data_completions(text, position, &ctx);
                if data.is_empty() {
                    shape_key_completions(text, position, dir.as_deref()).unwrap_or_default()
                } else {
                    data
                }
            } else if crate::tools::fields::in_string(&prefix) {
                Vec::new()
            } else {
                // after `t.` on a value whose declared shape is known: the
                // shape's keys, and nothing else
                match native_method_completions(text, position)
                    .or_else(|| shape_key_completions(text, position, dir.as_deref()))
                    .or_else(|| built_key_completions(text, position))
                {
                    Some(keys) => keys,
                    None => {
                        let mut items = named_arg_completions(text, position);
                        items.extend(completions(text, position));
                        items
                    }
                }
            };
            respond(connection, id, &CompletionResponse::Array(items))?;
        }
        lsp_types::request::DocumentSymbolRequest::METHOD => {
            let (id, params): (RequestId, lsp_types::DocumentSymbolParams) =
                req.extract(lsp_types::request::DocumentSymbolRequest::METHOD)?;
            let (text, nb) = read_doc(docs, &params.text_document.uri);
            let symbols: Vec<lsp_types::DocumentSymbol> = document_symbols(&text)
                .into_iter()
                .filter_map(|mut s| {
                    s.range = range_out(&nb, s.range)?;
                    s.selection_range = s.range;
                    Some(s)
                })
                .collect();
            respond(
                connection,
                id,
                &lsp_types::DocumentSymbolResponse::Nested(symbols),
            )?;
        }
        lsp_types::request::References::METHOD => {
            let (id, params): (RequestId, lsp_types::ReferenceParams) =
                req.extract(lsp_types::request::References::METHOD)?;
            let uri = params.text_document_position.text_document.uri.clone();
            let (text, nb) = read_doc(docs, &uri);
            let locs: Option<Vec<lsp_types::Location>> =
                refs_in(&text, &nb, params.text_document_position.position).map(|ranges| {
                    ranges
                        .into_iter()
                        .map(|range| lsp_types::Location {
                            uri: uri.clone(),
                            range,
                        })
                        .collect()
                });
            respond(connection, id, &locs)?;
        }
        lsp_types::request::DocumentHighlightRequest::METHOD => {
            let (id, params): (RequestId, lsp_types::DocumentHighlightParams) =
                req.extract(lsp_types::request::DocumentHighlightRequest::METHOD)?;
            let pos = params.text_document_position_params;
            let (text, nb) = read_doc(docs, &pos.text_document.uri);
            let highlights: Option<Vec<lsp_types::DocumentHighlight>> =
                refs_in(&text, &nb, pos.position).map(|ranges| {
                    ranges
                        .into_iter()
                        .map(|range| lsp_types::DocumentHighlight { range, kind: None })
                        .collect()
                });
            respond(connection, id, &highlights)?;
        }
        lsp_types::request::PrepareRenameRequest::METHOD => {
            let (id, params): (RequestId, lsp_types::TextDocumentPositionParams) =
                req.extract(lsp_types::request::PrepareRenameRequest::METHOD)?;
            let (text, _) = read_doc(docs, &params.text_document.uri);
            match prepare_rename(&text, params.position) {
                Ok(range) => respond(
                    connection,
                    id,
                    &Some(lsp_types::PrepareRenameResponse::Range(range)),
                )?,
                Err(message) => {
                    let resp = Response::new_err(
                        id,
                        lsp_server::ErrorCode::InvalidRequest as i32,
                        message,
                    );
                    connection.sender.send(Message::Response(resp))?;
                }
            }
        }
        lsp_types::request::Rename::METHOD => {
            let (id, params): (RequestId, lsp_types::RenameParams) =
                req.extract(lsp_types::request::Rename::METHOD)?;
            let uri = params.text_document_position.text_document.uri.clone();
            let (text, nb) = read_doc(docs, &uri);
            match rename_in(
                &text,
                &nb,
                params.text_document_position.position,
                &params.new_name,
            ) {
                Ok(edits) => {
                    let mut changes = std::collections::HashMap::new();
                    // a name a module shares: every file of the folder that
                    // imports it too (renamed here alone, it broke them)
                    match rename_across_edits(
                        docs,
                        &uri,
                        &text,
                        &nb,
                        params.text_document_position.position,
                        &params.new_name,
                        root,
                    ) {
                        Some(Err(message)) => {
                            let resp = Response::new_err(
                                id,
                                lsp_server::ErrorCode::InvalidRequest as i32,
                                message,
                            );
                            connection.sender.send(Message::Response(resp))?;
                            return Ok(());
                        }
                        Some(Ok(across)) if !across.is_empty() => changes = across,
                        _ => {
                            changes.insert(uri, edits);
                        }
                    }
                    respond(
                        connection,
                        id,
                        &lsp_types::WorkspaceEdit {
                            changes: Some(changes),
                            ..Default::default()
                        },
                    )?;
                }
                Err(message) => {
                    let resp = Response::new_err(
                        id,
                        lsp_server::ErrorCode::InvalidRequest as i32,
                        message,
                    );
                    connection.sender.send(Message::Response(resp))?;
                }
            }
        }
        lsp_types::request::SignatureHelpRequest::METHOD => {
            let (id, params): (RequestId, lsp_types::SignatureHelpParams) =
                req.extract(lsp_types::request::SignatureHelpRequest::METHOD)?;
            let pos = params.text_document_position_params;
            let (text, nb) = read_doc(docs, &pos.text_document.uri);
            let dir = doc_dir(&pos.text_document.uri);
            let help =
                pos_in(&nb, pos.position).and_then(|p| signature_help(&text, p, dir.as_deref()));
            respond(connection, id, &help)?;
        }
        lsp_types::request::HoverRequest::METHOD => {
            let (id, params): (RequestId, lsp_types::HoverParams) =
                req.extract(lsp_types::request::HoverRequest::METHOD)?;
            let pos = params.text_document_position_params;
            let dir = doc_dir(&pos.text_document.uri);
            let (text, nb) = read_doc(docs, &pos.text_document.uri);
            let answer = pos_in(&nb, pos.position).and_then(|p| hover(&text, p, dir.as_deref()));
            respond(connection, id, &answer)?;
        }
        lsp_types::request::GotoDefinition::METHOD => {
            let (id, params): (RequestId, lsp_types::GotoDefinitionParams) =
                req.extract(lsp_types::request::GotoDefinition::METHOD)?;
            let pos = params.text_document_position_params;
            let uri = pos.text_document.uri.clone();
            let dir = doc_dir(&uri);
            let (text, nb) = read_doc(docs, &uri);
            let at = pos_in(&nb, pos.position);
            let loc = at
                .and_then(|p| definition(&text, p, dir.as_deref()))
                .and_then(|(file, range)| {
                    let (target, range) = match file {
                        // Cross-file: the module file's own URI.
                        Some(path) => (Uri::from_file_path(path).ok()?, range),
                        // a notebook's own: its cell's place, or its param's key
                        None => (uri, range_out(&nb, range)?),
                    };
                    Some(lsp_types::GotoDefinitionResponse::Scalar(
                        lsp_types::Location { uri: target, range },
                    ))
                });
            respond(connection, id, &loc)?;
        }
        lsp_types::request::InlayHintRequest::METHOD => {
            let (id, params): (RequestId, lsp_types::InlayHintParams) =
                req.extract(lsp_types::request::InlayHintRequest::METHOD)?;
            let (text, nb) = read_doc(docs, &params.text_document.uri);
            let hints: Vec<lsp_types::InlayHint> = inlay_hints(&text, params.range)
                .into_iter()
                .filter(|h| nb.as_ref().is_none_or(|n| n.code_line(h.position.line)))
                .collect();
            respond(connection, id, &hints)?;
        }
        lsp_types::request::CodeActionRequest::METHOD => {
            let (id, params): (RequestId, lsp_types::CodeActionParams) =
                req.extract(lsp_types::request::CodeActionRequest::METHOD)?;
            let (text, nb) = read_doc(docs, &params.text_document.uri);
            let actions: Vec<lsp_types::CodeActionOrCommand> = code_actions(
                &text,
                &params.text_document.uri,
                params.range,
                &params.context.diagnostics,
            )
            .into_iter()
            // a notebook's: those that edit its cells only
            .filter(|a| match (&nb, a) {
                (Some(n), lsp_types::CodeActionOrCommand::CodeAction(ca)) => ca
                    .edit
                    .as_ref()
                    .and_then(|e| e.changes.as_ref())
                    .is_none_or(|ch| {
                        ch.values().flatten().all(|e| {
                            n.code_line(e.range.start.line) && n.code_line(e.range.end.line)
                        })
                    }),
                _ => true,
            })
            .collect();
            respond(connection, id, &actions)?;
        }
        lsp_types::request::WorkspaceSymbolRequest::METHOD => {
            let (id, params): (RequestId, lsp_types::WorkspaceSymbolParams) =
                req.extract(lsp_types::request::WorkspaceSymbolRequest::METHOD)?;
            let symbols = workspace_symbols(root, &params.query);
            respond(connection, id, &symbols)?;
        }
        lsp_types::request::SemanticTokensFullRequest::METHOD => {
            let (id, params): (RequestId, lsp_types::SemanticTokensParams) =
                req.extract(lsp_types::request::SemanticTokensFullRequest::METHOD)?;
            let (text, nb) = read_doc(docs, &params.text_document.uri);
            respond(
                connection,
                id,
                &lsp_types::SemanticTokensResult::Tokens(semantic_tokens(
                    &text,
                    0,
                    u32::MAX,
                    nb.as_ref(),
                )),
            )?;
        }
        lsp_types::request::SemanticTokensRangeRequest::METHOD => {
            let (id, params): (RequestId, lsp_types::SemanticTokensRangeParams) =
                req.extract(lsp_types::request::SemanticTokensRangeRequest::METHOD)?;
            let (text, nb) = read_doc(docs, &params.text_document.uri);
            respond(
                connection,
                id,
                &lsp_types::SemanticTokensRangeResult::Tokens(semantic_tokens(
                    &text,
                    params.range.start.line,
                    params.range.end.line,
                    nb.as_ref(),
                )),
            )?;
        }
        Formatting::METHOD => {
            let (id, params): (RequestId, lsp_types::DocumentFormattingParams) =
                req.extract(Formatting::METHOD)?;
            let uri = &params.text_document.uri;
            let edits = docs
                .get(uri)
                .map(|text| {
                    if notebook::is_notebook(uri) {
                        notebook_format_edits(text)
                    } else {
                        format_edits(text)
                    }
                })
                .unwrap_or_default();
            respond(connection, id, &edits)?;
        }
        _ => {
            // Politely decline anything we did not advertise.
            let resp = Response::new_err(
                req.id,
                lsp_server::ErrorCode::MethodNotFound as i32,
                format!("unhandled method {}", req.method),
            );
            connection.sender.send(Message::Response(resp))?;
        }
    }
    Ok(())
}

/// A file larger than this (about 6,000 lines) has its declarations
/// scanned rather than parsed.
const BIG_FILE_BYTES: usize = 256 * 1024;

/// How long the client must be quiet before an edited document's
/// diagnostics are published.
const DIAGNOSTICS_QUIET_MS: u64 = 40;

/// Byte offset of a wire position in `text` (UTF-16 column, clamped to
/// its line's end; a line past the end is the end).
fn offset_of(text: &str, pos: Position) -> usize {
    let mut at = 0usize;
    let mut line = 0u32;
    if pos.line > 0 {
        for (i, b) in text.bytes().enumerate() {
            if b == b'\n' {
                line += 1;
                if line == pos.line {
                    at = i + 1;
                    break;
                }
            }
        }
        if line < pos.line {
            return text.len();
        }
    }
    let rest = &text[at..];
    let end = rest.find('\n').unwrap_or(rest.len());
    let mut units = 0u32;
    for (b, ch) in rest[..end].char_indices() {
        if units >= pos.character {
            return at + b;
        }
        units += ch.len_utf16() as u32;
    }
    at + end
}

/// Apply one `didChange` content change to `text`.
fn apply_change(text: &mut String, change: lsp_types::TextDocumentContentChangeEvent) {
    match change.range {
        None => *text = change.text,
        Some(r) => {
            let a = offset_of(text, r.start);
            let b = offset_of(text, r.end).max(a);
            text.replace_range(a..b, &change.text);
        }
    }
}

/// Every semantic token of `text` (a cell's code, a file), as the server
/// colours it: what an exported notebook highlights its code by.
pub fn highlight_tokens(text: &str) -> Vec<super::semantic::Token> {
    let builtin = |w: &str| help().get_function(w).is_some();
    let mut modules: Vec<&str> = MODULES.to_vec();
    modules.extend_from_slice(USE_MODULES);
    super::semantic::tokens(text, &builtin, &modules)
}

/// The semantic tokens of `text`, those on lines `lo..=hi`.
fn semantic_tokens(
    text: &str,
    lo: u32,
    hi: u32,
    nb: Option<&notebook::Notebook>,
) -> lsp_types::SemanticTokens {
    let builtin = |w: &str| help().get_function(w).is_some();
    let mut modules: Vec<&str> = MODULES.to_vec();
    modules.extend_from_slice(USE_MODULES);
    // a range is lexed from the top (a string or a template may have
    // opened above it) to its last line, not to the file's end
    let cut = if hi == u32::MAX {
        text.len()
    } else {
        offset_of(text, Position::new(hi.saturating_add(1), 0))
    };
    let mut toks = super::semantic::tokens(&text[..cut], &builtin, &modules);
    // a notebook's: its cells' only (a param's `let` is not the file's text)
    if let Some(n) = nb {
        toks.retain(|t| n.code_line(t.line));
    }
    let data = super::semantic::encode(&toks, lo, hi);
    lsp_types::SemanticTokens {
        result_id: None,
        data: data
            .chunks(5)
            .map(|c| lsp_types::SemanticToken {
                delta_line: c[0],
                delta_start: c[1],
                length: c[2],
                token_type: c[3],
                token_modifiers_bitset: c[4],
            })
            .collect(),
    }
}

fn respond<T: serde::Serialize>(
    connection: &Connection,
    id: RequestId,
    value: &T,
) -> Result<(), Box<dyn Error + Sync + Send>> {
    let resp = Response::new_ok(id, serde_json::to_value(value)?);
    connection.sender.send(Message::Response(resp))?;
    Ok(())
}

fn publish(
    connection: &Connection,
    uri: &Uri,
    text: &str,
) -> Result<(), Box<dyn Error + Sync + Send>> {
    let dir = doc_dir(uri);
    let found = if notebook::is_notebook(uri) {
        notebook::read(text).diagnostics(text, dir.as_deref())
    } else {
        diagnostics(text, dir.as_deref())
    };
    send_diagnostics(connection, uri.clone(), found)
}

fn send_diagnostics(
    connection: &Connection,
    uri: Uri,
    diagnostics: Vec<Diagnostic>,
) -> Result<(), Box<dyn Error + Sync + Send>> {
    let params = PublishDiagnosticsParams {
        uri,
        diagnostics,
        version: None,
    };
    let note = lsp_server::Notification {
        method: PublishDiagnostics::METHOD.to_string(),
        params: serde_json::to_value(params)?,
    };
    connection.sender.send(Message::Notification(note))?;
    Ok(())
}

// ── cross-file modules ──────────────────────────────────────────────
/// The directory of a document URI, when it is a real file.
fn doc_dir(uri: &Uri) -> Option<std::path::PathBuf> {
    uri.to_file_path()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
}

// ── diagnostics ─────────────────────────────────────────────────────
/// A file's problems exactly as the server publishes them (what
/// `olang check --format json` writes): syntax, macro expansion, the
/// checker's errors and advisories, and the unused names as hints tagged
/// unnecessary; each with its rule as `code`.
pub fn file_diagnostics(text: &str, doc_dir: Option<&std::path::Path>) -> Vec<Diagnostic> {
    diagnostics(text, doc_dir)
}

fn diagnostics(text: &str, doc_dir: Option<&std::path::Path>) -> Vec<Diagnostic> {
    let parser = OlangParser::new();
    // Syntax always comes from the RAW parse, so its positions point into
    // the buffer the editor shows. For a macro-bearing file, the semantic
    // half then runs on the EXPANDED program — where generated functions
    // exist, so calling them is not an error — and every resulting
    // position is translated back through the expansion's line map: a
    // diagnostic in untouched code lands on its original line with its
    // original column (identical content), and one inside generated code
    // lands on the `@` site with the macro named. Expansion is pure and
    // per-keystroke cheap; a failing macro becomes a diagnostic at its
    // site rather than silence.
    match parser.parse_raw(text) {
        Err(e) => vec![parse_error_diagnostic(text, &e)],
        Ok(_) if parser.saw_macros() => {
            match crate::expand::expand_source_mapped_with_dir(text, doc_dir) {
                Err(message) => vec![expansion_error_diagnostic(text, &message)],
                Ok(exp) => match parser.parse_raw(&exp.text) {
                    // Splice validation makes this near-impossible; if it
                    // happens, say so at the top rather than hiding it.
                    Err(e) => vec![Diagnostic {
                        range: Range::new(Position::new(0, 0), Position::new(0, 1)),
                        severity: Some(DiagnosticSeverity::ERROR),
                        code: Some(lsp_types::NumberOrString::String("macro".to_string())),
                        source: Some("olang".to_string()),
                        message: format!("macro expansion produced text that does not parse: {e}"),
                        ..Default::default()
                    }],
                    Ok(expanded_program) => {
                        let mut out = program_diagnostics(&expanded_program, &exp.text, doc_dir);
                        for d in &mut out {
                            map_diagnostic(d, &exp.line_origins);
                        }
                        out.sort_by_key(|d| (d.range.start.line, d.range.start.character));
                        out.dedup_by(|a, b| a.range == b.range && a.message == b.message);
                        out
                    }
                },
            }
        }
        Ok(program) => program_diagnostics(&program, text, doc_dir),
    }
}

/// Translate one diagnostic's range from expanded-text coordinates back
/// to the buffer, through the expansion's line map.
fn map_diagnostic(d: &mut Diagnostic, origins: &[crate::expand::LineOrigin]) {
    let line = d.range.start.line as usize; // 0-based
    match origins.get(line) {
        Some(crate::expand::LineOrigin::Original(m)) => {
            let new_line = (*m as u32).saturating_sub(1);
            d.range.start.line = new_line;
            d.range.end.line = new_line;
        }
        Some(crate::expand::LineOrigin::Generated {
            macro_name,
            site_line,
        }) => {
            let new_line = (*site_line as u32).saturating_sub(1);
            d.range = Range::new(Position::new(new_line, 0), Position::new(new_line, 1));
            d.message = format!("in code generated by @{}: {}", macro_name, d.message);
        }
        None => {}
    }
}

/// A macro that failed to expand: the message carries "(line N)" from the
/// expander's site attribution — anchor the diagnostic there.
fn expansion_error_diagnostic(text: &str, message: &str) -> Diagnostic {
    let line = message
        .split("(line ")
        .nth(1)
        .and_then(|rest| {
            rest.chars()
                .take_while(|c| c.is_ascii_digit())
                .collect::<String>()
                .parse::<u32>()
                .ok()
        })
        .map(|l| l.saturating_sub(1))
        .unwrap_or_else(|| text.lines().position(|l| l.contains('@')).unwrap_or(0) as u32);
    Diagnostic {
        range: Range::new(Position::new(line, 0), Position::new(line, 1)),
        severity: Some(DiagnosticSeverity::ERROR),
        code: Some(lsp_types::NumberOrString::String("macro".to_string())),
        source: Some("olang".to_string()),
        message: message.to_string(),
        ..Default::default()
    }
}

/// The semantic half of `diagnostics`, over an already-parsed program and
/// the text its positions refer to (the buffer, or the expanded program).
///
/// Errors and warnings are exactly `olang check`'s for the file —
/// `check::file_diagnostics`, the same module resolution, scope rules and
/// promotions — so the editor's Problems and the checker never disagree.
/// (The server once ran its own analyzer here and reported its stops as
/// errors: an import of a builtin's name was a "duplicate", a constant
/// written below the function that reads it "undefined".) What the
/// checker does not say — a name declared and never read — is a hint,
/// tagged unnecessary: the editor fades it, and it is not a problem.
fn program_diagnostics(
    program: &crate::ast::Program,
    text: &str,
    doc_dir: Option<&std::path::Path>,
) -> Vec<Diagnostic> {
    // One walk answers both: the names the checker excuses or reports as
    // unimported, and the names nothing reads.
    let mut analyzer = Analyzer::new();
    let _ = analyzer.analyze_program(program);
    let unresolved = analyzer.get_undefined_variables();
    let lines: Vec<&str> = text.lines().collect();
    let mut out: Vec<Diagnostic> =
        crate::tools::check::file_diagnostics(program, text, doc_dir, unresolved)
            .into_iter()
            .map(|d| {
                let line = d.line.saturating_sub(1);
                let col = d.column.saturating_sub(1) as usize;
                let severity = if d.warning {
                    DiagnosticSeverity::WARNING
                } else {
                    DiagnosticSeverity::ERROR
                };
                Diagnostic {
                    range: line_range(
                        lines.get(line as usize).copied().unwrap_or(""),
                        line,
                        col,
                        col + 1,
                    ),
                    severity: Some(severity),
                    code: Some(lsp_types::NumberOrString::String(
                        crate::tools::check::rule_of(&d).to_string(),
                    )),
                    source: Some("olang".to_string()),
                    message: d.message,
                    ..Default::default()
                }
            })
            .collect();
    let unused = analyzer.get_unused_variables();
    if !unused.is_empty() {
        let sites = declaration_sites(text, &unused);
        // `// allow: unused` (or `all`) on the declaration's line
        let allows = crate::tools::allow::scan(text);
        out.extend(unused.into_iter().filter_map(|name| {
            let range = *sites.get(name.as_str())?;
            if allows.allows(range.start.line + 1, "unused") {
                return None;
            }
            Some(Diagnostic {
                range,
                severity: Some(DiagnosticSeverity::HINT),
                tags: Some(vec![lsp_types::DiagnosticTag::UNNECESSARY]),
                code: Some(lsp_types::NumberOrString::String("unused".to_string())),
                source: Some("olang".to_string()),
                message: format!("unused variable: {}", name),
                ..Default::default()
            })
        }));
    }
    out.sort_by(|a, b| {
        (a.range.start.line, a.range.start.character, &a.message).cmp(&(
            b.range.start.line,
            b.range.start.character,
            &b.message,
        ))
    });
    out.dedup_by(|a, b| a.message == b.message && a.range == b.range);
    out
}

fn parse_error_diagnostic(text: &str, e: &ParseError) -> Diagnostic {
    let (line, column, message) = match e {
        ParseError::Pest(pe) => {
            let (l, c) = match pe.line_col {
                pest::error::LineColLocation::Pos((l, c)) => (l, c),
                pest::error::LineColLocation::Span((l, c), _) => (l, c),
            };
            (l, c, format!("syntax error: {}", pe.variant.message()))
        }
        ParseError::InvalidSyntaxWithPosition {
            message,
            line,
            column,
            ..
        }
        | ParseError::UnexpectedTokenWithPosition {
            token: message,
            line,
            column,
            ..
        } => (*line, *column, message.clone()),
        other => (1, 1, other.to_string()),
    };
    // LSP is 0-based; the parser is 1-based, in characters. Highlight to
    // end of line, converted to UTF-16 at the wire.
    let l = line.saturating_sub(1) as u32;
    let c = column.saturating_sub(1);
    let line_len = text
        .lines()
        .nth(l as usize)
        .map(|s| s.chars().count())
        .unwrap_or(c + 1);
    Diagnostic {
        range: utf16_range(text, l, c, line_len.max(c + 1)),
        severity: Some(DiagnosticSeverity::ERROR),
        code: Some(lsp_types::NumberOrString::String("syntax".to_string())),
        source: Some("olang".to_string()),
        message,
        ..Default::default()
    }
}

/// Where each of `names` is declared, in one pass over `text`: the name
/// after `let`, `let mut`, `fn`, `type` or `share`, else its first
/// standalone occurrence outside a `//` comment (an import list, a
/// destructuring pattern), else anywhere. One scan for every name — a
/// scan per name was most of a 50,000-line file's diagnostics time.
fn declaration_sites<'a>(
    text: &str,
    names: &[&'a String],
) -> std::collections::HashMap<&'a str, Range> {
    use std::collections::HashMap;
    let wanted: HashMap<&str, &'a str> = names.iter().map(|n| (n.as_str(), n.as_str())).collect();
    let mut declared: HashMap<&'a str, Range> = HashMap::new();
    let mut first: HashMap<&'a str, Range> = HashMap::new();
    let mut in_comment: HashMap<&'a str, Range> = HashMap::new();
    let word = |c: char| c.is_alphanumeric() || c == '_';
    for (ln, line) in text.lines().enumerate() {
        let code_end = line.find("//").unwrap_or(line.len());
        let mut prev: &str = "";
        let mut prev2: &str = "";
        let mut chars = line.char_indices().peekable();
        while let Some((start, c)) = chars.next() {
            if !word(c) {
                continue;
            }
            let mut end = start + c.len_utf8();
            while let Some(&(i, d)) = chars.peek() {
                if !word(d) {
                    break;
                }
                end = i + d.len_utf8();
                chars.next();
            }
            let w = &line[start..end];
            if let Some(&name) = wanted.get(w) {
                let col = line[..start].chars().count();
                let range = || line_range(line, ln as u32, col, col + w.chars().count());
                if start >= code_end {
                    in_comment.entry(name).or_insert_with(range);
                } else {
                    let after_keyword = matches!(prev, "let" | "fn" | "type" | "share")
                        || (prev == "mut" && prev2 == "let");
                    if after_keyword {
                        declared.entry(name).or_insert_with(range);
                    }
                    first.entry(name).or_insert_with(range);
                }
            }
            prev2 = prev;
            prev = w;
        }
        if declared.len() == wanted.len() {
            break;
        }
    }
    for (name, r) in first.into_iter().chain(in_comment) {
        declared.entry(name).or_insert(r);
    }
    declared
}

// ── completions ─────────────────────────────────────────────────────
/// Context-aware completion. After `mod.` the items are that module's
/// functions, with signatures and documentation from the help registry —
/// the same entries `:help` prints. Anywhere else: keywords, global
/// builtins (from the registry, so nothing rotted survives here),
/// modules, and this file's own declarations.
/// The keys of a declared record shape, where the cursor is reading or
/// writing one: `map_get(t, "`, `map_set(t, "`, `map_has_key(t, "`,
/// `t["`, or `t.`, with `t` annotated `{ title: String, ... }` or with
/// an alias of one (`type Task = { ... }`, in this file or an imported
/// module). Text-based, so it answers while the line does not parse.
#[allow(clippy::question_mark)]
fn shape_key_completions(
    text: &str,
    pos: Position,
    doc_dir: Option<&std::path::Path>,
) -> Option<Vec<CompletionItem>> {
    let line = text.lines().nth(pos.line as usize)?;
    let cursor = utf16_to_char_col(line, pos.character);
    let head: String = line.chars().take(cursor).collect();
    let ident = |s: &str| -> Option<String> {
        let name: String = s
            .chars()
            .rev()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        (!name.is_empty()).then_some(name)
    };
    // Strip the partial key being typed (past the character before it,
    // which may be wider than a byte: `// ─` in a comment).
    let typed_from = head
        .char_indices()
        .rev()
        .find(|(_, c)| !(c.is_alphanumeric() || *c == '_'))
        .map(|(i, c)| i + c.len_utf8())
        .unwrap_or(0);
    let before = &head[..typed_from];
    let (receiver, quoted) = if let Some(rest) = before.strip_suffix('"') {
        let rest = rest.trim_end();
        if let Some(r) = rest.strip_suffix('[') {
            (ident(r)?, true)
        } else if let Some(r) = rest.strip_suffix(',') {
            // `map_get(t, "` — the receiver is the call's first argument.
            let r = r.trim_end();
            let name = ident(r)?;
            let call = r[..r.len() - name.len()].trim_end();
            let call = call.strip_suffix('(')?;
            let f = ident(call)?;
            if !matches!(
                f.as_str(),
                "map_get" | "map_set" | "map_has_key" | "map_remove"
            ) {
                return None;
            }
            (name, true)
        } else {
            return None;
        }
    } else if let Some(r) = before.strip_suffix('.') {
        (ident(r)?, false)
    } else {
        return None;
    };
    // The receiver's annotation: `name: <annotation>` anywhere above the
    // cursor (a parameter or a let), nearest first.
    let above: String = text
        .lines()
        .take(pos.line as usize + 1)
        .collect::<Vec<_>>()
        .join("\n");
    let needle = format!("{}:", receiver);
    let mut annotation = None;
    let mut search = above.as_str();
    while let Some(at) = search.rfind(&needle) {
        let boundary_ok = at == 0
            || !search[..at]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_alphanumeric() || c == '_');
        if boundary_ok {
            annotation = Some(search[at + needle.len()..].trim_start().to_string());
            break;
        }
        search = &search[..at];
    }
    let annotation = annotation?;
    let fields = if annotation.starts_with('{') {
        record_fields(&annotation)
    } else {
        let alias: String = annotation
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        if alias.is_empty() {
            return None;
        }
        let decl = format!("type {} = {{", alias);
        let mut sources = vec![text.to_string()];
        // The imports alone: the rest of the file need not parse.
        let uses: String = text
            .lines()
            .filter(|l| {
                let t = l.trim_start();
                t.starts_with("use ") || t.starts_with("share use ")
            })
            .collect::<Vec<_>>()
            .join("\n");
        sources.extend(
            crate::tools::check::module_programs(&uses, doc_dir)
                .into_iter()
                .map(|(_, src, _)| src),
        );
        sources.iter().find_map(|src| {
            src.find(&decl)
                .map(|at| record_fields(&src[at + decl.len() - 1..]))
        })?
    };
    if fields.is_empty() {
        return None;
    }
    Some(
        fields
            .into_iter()
            .map(|(name, ty)| CompletionItem {
                label: name.clone(),
                kind: Some(CompletionItemKind::FIELD),
                detail: Some(ty),
                insert_text: Some(if quoted { name.clone() } else { name }),
                ..Default::default()
            })
            .collect(),
    )
}

/// `{ title: String, tags: [String] }` → its (name, type text) pairs.
/// `text` starts at the opening brace; nesting is respected.
fn record_fields(text: &str) -> Vec<(String, String)> {
    let mut depth = 0i32;
    let mut body = String::new();
    for c in text.chars() {
        match c {
            '{' | '[' | '(' | '<' => {
                depth += 1;
                if depth > 1 {
                    body.push(c);
                }
            }
            '}' | ']' | ')' | '>' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
                body.push(c);
            }
            _ if depth >= 1 => body.push(c),
            _ => {}
        }
    }
    let mut out = Vec::new();
    let mut level = 0i32;
    let mut part = String::new();
    for c in body.chars().chain(std::iter::once(',')) {
        match c {
            '{' | '[' | '(' | '<' => {
                level += 1;
                part.push(c);
            }
            '}' | ']' | ')' | '>' => {
                level -= 1;
                part.push(c);
            }
            ',' if level == 0 => {
                if let Some((name, ty)) = part.split_once(':') {
                    let name = name.trim();
                    if !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_') {
                        out.push((name.to_string(), ty.trim().to_string()));
                    }
                }
                part.clear();
            }
            _ => part.push(c),
        }
    }
    out
}

/// After `name.`, the keys the maps and objects built for `name` in this
/// file have (the checker's key analysis, `tools::keys`): the line being
/// typed is read without its `.partial`, so the file parses.
fn built_key_completions(text: &str, pos: Position) -> Option<Vec<CompletionItem>> {
    if text.len() > BIG_FILE_BYTES {
        return None;
    }
    let line_no = pos.line as usize;
    let line = text.lines().nth(line_no)?;
    let cursor = utf16_to_char_col(line, pos.character);
    let chars: Vec<char> = line.chars().collect();
    let mut i = cursor.min(chars.len());
    while i > 0 && (chars[i - 1].is_alphanumeric() || chars[i - 1] == '_') {
        i -= 1;
    }
    if i == 0 || chars[i - 1] != '.' {
        return None;
    }
    let mut j = i - 1;
    while j > 0 && (chars[j - 1].is_alphanumeric() || chars[j - 1] == '_') {
        j -= 1;
    }
    let receiver: String = chars[j..i - 1].iter().collect();
    if receiver.is_empty() || receiver.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    if MODULES.contains(&receiver.as_str()) || USE_MODULES.contains(&receiver.as_str()) {
        return None;
    }
    // the line without the `.partial` being typed
    let fixed_line: String = chars[..i - 1]
        .iter()
        .chain(chars[cursor.min(chars.len())..].iter())
        .collect();
    let fixed: String = text
        .lines()
        .enumerate()
        .map(|(n, l)| if n == line_no { fixed_line.as_str() } else { l })
        .collect::<Vec<_>>()
        .join("\n");
    let program = OlangParser::new().parse_raw(&fixed).ok()?;
    let keys = crate::tools::keys::keys_of_name(&program, &receiver)?;
    Some(
        keys.into_iter()
            .map(|k| CompletionItem {
                label: k.clone(),
                kind: Some(CompletionItemKind::FIELD),
                detail: Some(format!("a key of {receiver}")),
                insert_text: Some(k),
                ..Default::default()
            })
            .collect(),
    )
}

/// The text before `pos`: every line above it and its own up to the caret.
/// Whether the end of `prefix` (a text up to the cursor) is inside a `//`
/// comment on its last line: two slashes outside a string.
fn in_line_comment(prefix: &str) -> bool {
    let line = prefix.rsplit('\n').next().unwrap_or("");
    let mut in_str = false;
    let mut esc = false;
    let mut prev = '\0';
    for c in line.chars() {
        if in_str {
            if esc {
                esc = false;
            } else if c == '\\' {
                esc = true;
            } else if c == '"' {
                in_str = false;
            }
        } else if c == '"' {
            in_str = true;
        } else if c == '/' && prev == '/' {
            return true;
        }
        prev = if in_str { '\0' } else { c };
    }
    false
}

fn text_before(text: &str, pos: Position) -> String {
    let mut out = String::new();
    for (n, line) in text.split('\n').enumerate() {
        if n == pos.line as usize {
            let cursor = utf16_to_char_col(line, pos.character);
            out.extend(line.chars().take(cursor));
            break;
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// The fields that complete at a data place (`fields::context`) as the
/// program's literals give them: the receiver's verbs followed from the
/// nearest `let` of the name it starts from (`ods.frame([["a", …]])`,
/// `ods.read_csv("a,b\n…")`, `#{ "k": … }`), else the keys the checker's
/// key analysis finds built for that name. A value read at run time (a
/// CSV file) has none here: a notebook's kernel completes those.
fn data_completions(
    text: &str,
    pos: Position,
    ctx: &crate::tools::fields::Context,
) -> Vec<CompletionItem> {
    use crate::tools::fields;
    // the bindings above the caret's line (its own may be the one typed)
    let above: String = text
        .split('\n')
        .take(pos.line as usize)
        .collect::<Vec<_>>()
        .join("\n");
    let mut depth = 0u32;
    let mut program_keys: Option<Option<crate::ast::Program>> = None;
    let mut resolve = |n: &str| -> Option<fields::Fields> {
        depth += 1;
        if depth > 16 {
            return None;
        }
        if let Some(init) = fields::binding_text(&above, n) {
            let mut inner = |m: &str| {
                fields::binding_text(&above, m)
                    .and_then(|t| fields::fields_of(&t, &mut |_: &str| None))
            };
            if let Some(f) = fields::fields_of(&init, &mut inner) {
                return Some(f);
            }
        }
        // the keys the program builds for the name (its line left out, so
        // the rest parses)
        let program = program_keys.get_or_insert_with(|| {
            let fixed: String = text
                .split('\n')
                .enumerate()
                .map(|(k, l)| if k == pos.line as usize { "" } else { l })
                .collect::<Vec<_>>()
                .join("\n");
            OlangParser::new().parse_raw(&fixed).ok()
        });
        let keys = crate::tools::keys::keys_of_name(program.as_ref()?, n)?;
        Some(fields::Fields {
            kind: "map",
            fields: keys.into_iter().map(|k| (k, String::new())).collect(),
        })
    };
    let Some(found) = fields::fields_of(&ctx.receiver, &mut resolve) else {
        return Vec::new();
    };
    if !found.answers(ctx.want) {
        return Vec::new();
    }
    let what = if found.kind == "frame" || found.kind == "table" {
        "a column"
    } else {
        "a key"
    };
    found
        .fields
        .into_iter()
        .map(|(name, ty)| CompletionItem {
            label: name.clone(),
            kind: Some(CompletionItemKind::FIELD),
            detail: Some(if ty.is_empty() { what.to_string() } else { ty }),
            insert_text: Some(name),
            ..Default::default()
        })
        .collect()
}

fn completions(text: &str, pos: Position) -> Vec<CompletionItem> {
    // The module receiver, if the cursor sits right after `name.`.
    let line = text.lines().nth(pos.line as usize).unwrap_or("");
    // On a `use` line, complete importable module names: the embedded
    // olang packages, the shelf, and the local lib/ files.
    {
        let cursor = utf16_to_char_col(line, pos.character);
        let head: String = line.chars().take(cursor).collect();
        let t = head.trim_start();
        let after_use = t.strip_prefix("share ").unwrap_or(t).strip_prefix("use ");
        if let Some(rest) = after_use
            && rest
                .chars()
                .all(|c| c.is_alphanumeric() || c == '_' || c == '.')
        {
            return use_completions();
        }
    }
    let cursor = utf16_to_char_col(line, pos.character);
    let chars: Vec<char> = line.chars().collect();
    let mut i = cursor;
    // Skip back over the partial word being typed.
    while i > 0 && (chars[i - 1].is_alphanumeric() || chars[i - 1] == '_') {
        i -= 1;
    }
    if i > 0 && chars[i - 1] == '.' {
        let mut j = i - 1;
        while j > 0 && (chars[j - 1].is_alphanumeric() || chars[j - 1] == '_') {
            j -= 1;
        }
        let receiver: String = chars[j..i - 1].iter().collect();
        if MODULES.contains(&receiver.as_str()) || USE_MODULES.contains(&receiver.as_str()) {
            return module_completions(&receiver);
        }
    }

    let mut items: Vec<CompletionItem> = Vec::new();
    for kw in KEYWORDS {
        items.push(CompletionItem {
            label: kw.to_string(),
            kind: Some(CompletionItemKind::KEYWORD),
            detail: Some("keyword".to_string()),
            ..Default::default()
        });
    }
    // Global builtins: every registry entry without a module prefix.
    let mut names = help().get_function_names();
    names.sort();
    for name in names {
        if name.contains('.') {
            continue;
        }
        let doc = help().get_function(&name);
        items.push(CompletionItem {
            label: name.clone(),
            kind: Some(CompletionItemKind::FUNCTION),
            detail: doc.map(|d| d.syntax.clone()),
            documentation: doc.map(doc_markup),
            ..Default::default()
        });
    }
    for m in MODULES {
        items.push(CompletionItem {
            label: m.to_string(),
            kind: Some(CompletionItemKind::MODULE),
            detail: Some("stdlib module".to_string()),
            ..Default::default()
        });
    }
    for m in USE_MODULES {
        items.push(CompletionItem {
            label: m.to_string(),
            kind: Some(CompletionItemKind::MODULE),
            detail: Some(format!("embedded package (use {m})")),
            ..Default::default()
        });
    }
    let mut seen = std::collections::HashSet::new();
    for (name, detail, _) in declarations(text) {
        if seen.insert(name.clone()) {
            let kind = if detail.starts_with("fn ") {
                CompletionItemKind::FUNCTION
            } else if detail.starts_with("type ") {
                CompletionItemKind::STRUCT
            } else {
                CompletionItemKind::VARIABLE
            };
            items.push(CompletionItem {
                label: name,
                kind: Some(kind),
                detail: Some(detail),
                ..Default::default()
            });
        }
    }
    items
}

fn module_completions(module: &str) -> Vec<CompletionItem> {
    let mut names = help().functions_in_module(module);
    names.sort();
    names
        .into_iter()
        .map(|qualified| {
            let doc = help().get_function(&qualified);
            let label = qualified
                .rsplit_once('.')
                .map(|(_, f)| f.to_string())
                .unwrap_or(qualified.clone());
            CompletionItem {
                label,
                kind: Some(CompletionItemKind::FUNCTION),
                detail: doc.map(|d| d.syntax.clone()),
                documentation: doc.map(doc_markup),
                ..Default::default()
            }
        })
        .collect()
}

fn doc_markup(d: &crate::help::FunctionDoc) -> lsp_types::Documentation {
    lsp_types::Documentation::MarkupContent(lsp_types::MarkupContent {
        kind: lsp_types::MarkupKind::Markdown,
        value: format!(
            "```olang\n{} -> {}\n```\n\n{}",
            d.syntax, d.return_type, d.description
        ),
    })
}

// ── declarations by span (the spans rung) ───────────────────────────
/// A top-level declaration's name, kind label, and 1-based span. When
/// the file does not parse — which is most moments in a live editor,
/// mid-keystroke — falls back to a line scan, so hover, definition, and
/// completion keep working while the user types.
fn declarations(text: &str) -> Vec<(String, String, (u32, u32))> {
    // A very large file is scanned, not parsed: the parse of 50,000 lines
    // is half a second, and completion and the outline ask on every edit.
    // The scan keeps what the parse would (the top level).
    if text.len() > BIG_FILE_BYTES {
        return scan_declarations_at(text, true);
    }
    let parser = OlangParser::new();
    let Ok(program) = parser.parse_raw(text) else {
        return scan_declarations(text);
    };
    let mut out = Vec::new();
    for stmt in &program.statements {
        use crate::ast::{Pattern, Statement};
        let stmt = stmt.unwrapped();
        match stmt {
            Statement::FunctionDecl(f) => {
                if let Some(span) = f.name_span {
                    let params: Vec<&str> = f.parameters.iter().map(|p| p.name.as_str()).collect();
                    out.push((
                        f.name.clone(),
                        format!("fn {}({})", f.name, params.join(", ")),
                        span,
                    ));
                }
            }
            Statement::TypeDecl(t) => {
                if let Some(span) = t.name_span {
                    out.push((t.name.clone(), format!("type {}", t.name), span));
                }
            }
            Statement::LetDecl(l) => {
                if let (Some(span), Pattern::Identifier(name)) = (l.name_span, &l.pattern) {
                    out.push((name.clone(), format!("let {}", name), span));
                }
            }
            Statement::MetaFnDecl { decl, .. } => {
                if let Some(span) = decl.name_span {
                    let params: Vec<&str> =
                        decl.parameters.iter().map(|p| p.name.as_str()).collect();
                    out.push((
                        decl.name.clone(),
                        format!("meta fn {}({})", decl.name, params.join(", ")),
                        span,
                    ));
                }
            }
            Statement::ShareDecl(sd) => {
                use crate::ast::ShareDecl;
                match sd {
                    ShareDecl::Function(f) => {
                        if let Some(span) = f.name_span {
                            let params: Vec<&str> =
                                f.parameters.iter().map(|p| p.name.as_str()).collect();
                            out.push((
                                f.name.clone(),
                                format!("share fn {}({})", f.name, params.join(", ")),
                                span,
                            ));
                        }
                    }
                    ShareDecl::Let(l) => {
                        if let (Some(span), Pattern::Identifier(name)) = (l.name_span, &l.pattern) {
                            out.push((name.clone(), format!("share let {}", name), span));
                        }
                    }
                    ShareDecl::Type(t) => {
                        if let Some(span) = t.name_span {
                            out.push((t.name.clone(), format!("share type {}", t.name), span));
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    out
}

/// Declarations by text scan — the mid-edit fallback. 1-based spans,
/// like the parser's.
fn scan_declarations(text: &str) -> Vec<(String, String, (u32, u32))> {
    scan_declarations_at(text, false)
}

/// The scan; `top_only` keeps the declarations in the first column.
fn scan_declarations_at(text: &str, top_only: bool) -> Vec<(String, String, (u32, u32))> {
    let mut out = Vec::new();
    for (ln, line) in text.lines().enumerate() {
        let trimmed = line.trim_start();
        let indent = line.chars().count() - trimmed.chars().count();
        if top_only && indent > 0 {
            continue;
        }
        for (prefix, label) in [
            ("meta fn ", "meta fn"),
            ("share fn ", "share fn"),
            ("share let ", "share let"),
            ("share type ", "share type"),
            ("fn ", "fn"),
            ("type ", "type"),
            ("let mut ", "let"),
            ("let ", "let"),
        ] {
            if let Some(rest) = trimmed.strip_prefix(prefix) {
                let name: String = rest
                    .chars()
                    .take_while(|c| c.is_alphanumeric() || *c == '_')
                    .collect();
                if !name.is_empty() {
                    let col = indent + prefix.chars().count();
                    out.push((
                        name.clone(),
                        format!("{label} {name}"),
                        (ln as u32 + 1, col as u32 + 1),
                    ));
                }
                break;
            }
        }
    }
    out
}

/// The document outline: every top-level declaration, plus test blocks.
fn document_symbols(text: &str) -> Vec<lsp_types::DocumentSymbol> {
    let mut out: Vec<lsp_types::DocumentSymbol> = Vec::new();
    let mut push = |name: String, detail: String, kind: lsp_types::SymbolKind, range: Range| {
        #[allow(deprecated)]
        out.push(lsp_types::DocumentSymbol {
            name,
            detail: Some(detail),
            kind,
            tags: None,
            deprecated: None,
            range,
            selection_range: range,
            children: None,
        });
    };
    // the lines once: a range from the line in hand, not a walk from the
    // top for each symbol (which made a 50,000-line outline a second)
    let lines: Vec<&str> = text.lines().collect();
    let line_range = |ln: u32, a: usize, b: usize| {
        let l = lines.get(ln as usize).copied().unwrap_or("");
        Range::new(
            Position::new(ln, char_to_utf16_col(l, a)),
            Position::new(ln, char_to_utf16_col(l, b)),
        )
    };
    for (name, detail, span) in declarations(text) {
        let kind = symbol_kind(&detail);
        let (line, col) = (span.0.saturating_sub(1), span.1.saturating_sub(1) as usize);
        push(
            name.clone(),
            detail,
            kind,
            line_range(line, col, col + name.chars().count()),
        );
    }
    // Test blocks, by text scan — like the declarations fallback, this
    // keeps the outline complete while the file is mid-edit.
    for (ln, line) in text.lines().enumerate() {
        let trimmed = line.trim_start();
        if let Some(rest) = trimmed.strip_prefix("test ")
            && let Some(name) = rest.trim_start().strip_prefix('"')
            && let Some((name, _)) = name.split_once('"')
        {
            let range = line_range(ln as u32, 0, 4);
            push(
                format!("test \"{name}\""),
                "test block".to_string(),
                lsp_types::SymbolKind::EVENT,
                range,
            );
        }
    }
    out
}

/// The identifier under the cursor (wire position), and its qualified
/// form when preceded by `module.` — `("trim", Some("str.trim"))`.
fn word_at(text: &str, pos: Position) -> Option<(String, Option<String>)> {
    let line = text.lines().nth(pos.line as usize)?;
    let chars: Vec<char> = line.chars().collect();
    let cursor = utf16_to_char_col(line, pos.character);
    let mut start = cursor.min(chars.len());
    while start > 0 && (chars[start - 1].is_alphanumeric() || chars[start - 1] == '_') {
        start -= 1;
    }
    let mut end = start;
    while end < chars.len() && (chars[end].is_alphanumeric() || chars[end] == '_') {
        end += 1;
    }
    if end == start {
        return None;
    }
    let word: String = chars[start..end].iter().collect();
    let qualified = (start > 0 && chars[start - 1] == '.').then(|| {
        let mut j = start - 1;
        while j > 0 && (chars[j - 1].is_alphanumeric() || chars[j - 1] == '_') {
            j -= 1;
        }
        let receiver: String = chars[j..start - 1].iter().collect();
        format!("{receiver}.{word}")
    });
    Some((word, qualified))
}

/// Every standalone occurrence of `name` in `text`, as wire ranges.
/// Word-boundary exact, so `count` never matches `counter`.
fn occurrences(text: &str, name: &str) -> Vec<Range> {
    let mut out = Vec::new();
    for (ln, line) in text.lines().enumerate() {
        let chars: Vec<char> = line.chars().collect();
        let target: Vec<char> = name.chars().collect();
        let mut i = 0;
        while i + target.len() <= chars.len() {
            if chars[i..i + target.len()] == target[..] {
                let before_ok = i == 0 || !(chars[i - 1].is_alphanumeric() || chars[i - 1] == '_');
                let after = chars.get(i + target.len());
                let after_ok = !after.is_some_and(|c| c.is_alphanumeric() || *c == '_');
                if before_ok && after_ok {
                    out.push(Range::new(
                        Position::new(ln as u32, char_to_utf16_col(line, i)),
                        Position::new(ln as u32, char_to_utf16_col(line, i + target.len())),
                    ));
                    i += target.len();
                    continue;
                }
            }
            i += 1;
        }
    }
    out
}

/// The name a references, highlight or rename request at `pos` is about:
/// the word there (in a notebook, a cell's or a param's key, or a word of
/// a `${expr}` in prose).
fn word_of(text: &str, nb: &Option<notebook::Notebook>, pos: Position) -> Option<String> {
    match pos_in(nb, pos) {
        Some(p) => word_at(text, p).map(|(w, _)| w),
        None => nb.as_ref()?.prose_word(pos),
    }
}

/// What the name at `pos` (the file's) reads, by the checker's scoping
/// (`scope_refs`): in a notebook a cell's name or a param's key, or a
/// word of a `${expr}` in prose (the module's name). `None` when the
/// program does not parse or no name is there.
fn resolved_at(
    text: &str,
    nb: &Option<notebook::Notebook>,
    pos: Position,
) -> Option<crate::tools::scope_refs::Resolved> {
    match pos_in(nb, pos) {
        Some(p) => {
            let line = text.split('\n').nth(p.line as usize)?;
            crate::tools::scope_refs::resolve_at(text, p.line, utf16_to_char_col(line, p.character))
        }
        None => {
            let word = nb.as_ref()?.prose_word(pos)?;
            crate::tools::scope_refs::resolve_top(text, &word)
        }
    }
}

/// The places a resolved name is read and bound, as the file's ranges
/// (a notebook's prose `${expr}`s too when it is the module's name).
fn resolved_ranges(
    text: &str,
    nb: &Option<notebook::Notebook>,
    r: &crate::tools::scope_refs::Resolved,
) -> Vec<Range> {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut out: Vec<Range> = r
        .places
        .iter()
        .filter_map(|&(l, a, b)| {
            let line = lines.get(l as usize)?;
            range_out(
                nb,
                Range::new(
                    Position::new(l, char_to_utf16_col(line, a)),
                    Position::new(l, char_to_utf16_col(line, b)),
                ),
            )
        })
        .collect();
    if let Some(n) = nb
        && r.top_level
    {
        out.extend(n.prose_occurrences(&r.name));
    }
    out.sort_by_key(|r| (r.start.line, r.start.character));
    out.dedup();
    out
}

/// References and highlights at `pos`: the places reading the same
/// binding (a shadowed name inside a function, a lambda, a loop or a
/// block is its own); by spelling when the program does not parse.
fn refs_in(text: &str, nb: &Option<notebook::Notebook>, pos: Position) -> Option<Vec<Range>> {
    match resolved_at(text, nb, pos) {
        Some(r) => Some(resolved_ranges(text, nb, &r)),
        None => word_of(text, nb, pos).map(|word| occurrences_in(text, nb, &word)),
    }
}

/// Every occurrence of `name`, as the file's ranges: a notebook's cells,
/// its param's key and the `${expr}`s of its prose that read it.
fn occurrences_in(text: &str, nb: &Option<notebook::Notebook>, name: &str) -> Vec<Range> {
    let mut out: Vec<Range> = occurrences(text, name)
        .into_iter()
        .filter_map(|r| range_out(nb, r))
        .collect();
    if let Some(n) = nb {
        out.extend(n.prose_occurrences(name));
        out.sort_by_key(|r| (r.start.line, r.start.character));
    }
    out
}

/// A rename at `pos`: `rename`'s edits as the file's (a notebook's cells,
/// its param's key and its prose's `${expr}`s together).
fn rename_in(
    text: &str,
    nb: &Option<notebook::Notebook>,
    pos: Position,
    new_name: &str,
) -> Result<Vec<TextEdit>, String> {
    // by binding when the program parses: a name bound in it is the
    // person's (a `let count` too), and a shadowing one is its own
    if let Some(r) = resolved_at(text, nb, pos)
        && r.bound
    {
        rename_checks(&r.name, None, new_name, true, text)?;
        // a pattern's field shorthand keeps its field: `{ x }` → `{ x: y }`
        let shorthands = resolved_ranges(
            text,
            nb,
            &crate::tools::scope_refs::Resolved {
                places: r.shorthands.clone(),
                top_level: false,
                ..r.clone()
            },
        );
        let edits: Vec<TextEdit> = resolved_ranges(text, nb, &r)
            .into_iter()
            .map(|range| TextEdit {
                range,
                new_text: if shorthands.contains(&range) {
                    format!("{}: {}", r.name, new_name)
                } else {
                    new_name.to_string()
                },
            })
            .collect();
        if edits.is_empty() {
            return Err(format!("'{}' does not occur in this file", r.name));
        }
        return Ok(edits);
    }
    let Some(n) = nb else {
        return rename(text, pos, new_name);
    };
    // a word of prose: renamed where the program reads it
    let at = match n.pos_in(pos) {
        Some(p) => p,
        None => {
            let word = n
                .prose_word(pos)
                .ok_or_else(|| "nothing to rename here".to_string())?;
            let found = occurrences(text, &word)
                .into_iter()
                .next()
                .ok_or_else(|| format!("'{word}' is defined in no cell of this notebook"))?;
            found.start
        }
    };
    let (word, _) = word_at(text, at).ok_or_else(|| "nothing to rename here".to_string())?;
    let mut edits: Vec<TextEdit> = rename(text, at, new_name)?
        .into_iter()
        .filter_map(|e| {
            Some(TextEdit {
                range: n.range_out(e.range)?,
                new_text: e.new_text,
            })
        })
        .collect();
    edits.extend(
        n.prose_occurrences(&word)
            .into_iter()
            .map(|range| TextEdit {
                range,
                new_text: new_name.to_string(),
            }),
    );
    edits.sort_by_key(|e| (e.range.start.line, e.range.start.character));
    Ok(edits)
}

/// A notebook formatted (`olang fmt`'s: each cell's code, the prose left
/// as it is): one edit of the whole text, or none.
fn notebook_format_edits(text: &str) -> Vec<TextEdit> {
    match crate::notebook::format(text) {
        Some(t) if t != text => {
            let lines: Vec<&str> = text.split('\n').collect();
            let last = lines.len().saturating_sub(1) as u32;
            let end = char_to_utf16_col(lines.last().copied().unwrap_or(""), usize::MAX);
            vec![TextEdit {
                range: Range::new(Position::new(0, 0), Position::new(last, end)),
                new_text: t,
            }]
        }
        _ => Vec::new(),
    }
}

fn span_range(text: &str, span: (u32, u32), name_len: usize) -> Range {
    // Parser spans are 1-based (line, char-column).
    let (line, col) = (span.0.saturating_sub(1), span.1.saturating_sub(1) as usize);
    utf16_range(text, line, col, col + name_len)
}

fn hover(text: &str, pos: Position, doc_dir: Option<&std::path::Path>) -> Option<lsp_types::Hover> {
    let (word, qualified) = word_at(text, pos)?;
    // Registry entries first for qualified names (`str.trim`), then local
    // declarations, then bare registry names, then imported modules.
    if let Some(q) = &qualified
        && let Some(d) = help().get_function(q)
    {
        return Some(help_hover(d));
    }
    if let Some((name, detail, _)) = declarations(text).into_iter().find(|(n, _, _)| *n == word) {
        // The checker's view carries annotation types but degrades an
        // unannotated `fn double(x)` to `fn double` — keep whichever
        // string says more.
        let typed = OlangParser::new()
            .parse_raw(text)
            .ok()
            .and_then(|program| crate::tools::check::hover_types(&program).remove(&name));
        return Some(decl_hover(text, &name, best_sig(typed, detail), None));
    }
    if let Some(d) = help().get_function(&word) {
        return Some(help_hover(d));
    }
    // Imported names hover with their module's signature.
    let (path, src, prog) = crate::tools::check::module_programs(text, doc_dir)
        .into_iter()
        .find(|(_, src, _)| declarations(src).iter().any(|(n, _, _)| *n == word))?;
    let detail = crate::tools::check::hover_types(&prog)
        .remove(&word)
        .or_else(|| {
            declarations(&src)
                .into_iter()
                .find(|(n, _, _)| *n == word)
                .map(|(_, d, _)| d)
        })?;
    let from = path
        .file_name()
        .map(|f| f.to_string_lossy().into_owned())
        .unwrap_or_default();
    Some(decl_hover(&src, &word, detail, Some(&from)))
}

/// A user declaration's hover: the real signature, and the author's
/// `///` doc block when one exists — the editor speaks with the same
/// voice as `:help`, which reads the identical convention.
/// A declaration of this file as hover shows it: the signature line and
/// its `///` doc. What `meta.types` answers, so the two agree.
#[derive(Debug, Clone, PartialEq)]
pub struct DeclSig {
    pub name: String,
    pub code: String,
    pub doc: String,
    /// 1-based line and character column of the name.
    pub span: (u32, u32),
}

/// The richer of the checker's typed signature and the declaration's
/// plain one: the checker keeps annotation types but degrades an
/// unannotated `fn double(x)` to `fn double`.
fn best_sig(typed: Option<String>, detail: String) -> String {
    match typed {
        Some(t) if t.len() >= detail.len() => t,
        _ => detail,
    }
}

/// The signature line hover shows for `sig`, with its doc item.
fn sig_code(item: Option<&crate::tools::doc::Item>, sig: String) -> (String, String) {
    let shared = item.map(|i| i.shared).unwrap_or(false);
    // In a file that does not currently parse, the declaration scanner
    // degrades to bare names; the doc extractor's signature is
    // text-level and keeps the parameter list — prefer it when richer.
    let sig = match item {
        Some(i) if !sig.contains('(') && i.signature.contains('(') => {
            format!("{} {}", i.kind, i.signature)
        }
        _ => sig,
    };
    let mut code = String::new();
    if shared && !sig.starts_with("share ") {
        code.push_str("share ");
    }
    code.push_str(&sig);
    (code, item.map(|i| i.doc.clone()).unwrap_or_default())
}

/// Every top-level declaration of `text` with the signature hover shows
/// for it, in order.
pub fn signatures(text: &str) -> Vec<DeclSig> {
    let typed = OlangParser::new()
        .parse_raw(text)
        .ok()
        .map(|program| crate::tools::check::hover_types(&program))
        .unwrap_or_default();
    let items = crate::tools::doc::extract(text).items;
    declarations(text)
        .into_iter()
        .map(|(name, detail, span)| {
            let sig = best_sig(typed.get(&name).cloned(), detail);
            let (code, doc) = sig_code(items.iter().find(|i| i.name == name), sig);
            DeclSig {
                name,
                code,
                doc,
                span,
            }
        })
        .collect()
}

fn decl_hover(source: &str, name: &str, sig: String, from: Option<&str>) -> lsp_types::Hover {
    let item = crate::tools::doc::extract(source)
        .items
        .into_iter()
        .find(|i| i.name == name);
    let (mut code, doc) = sig_code(item.as_ref(), sig);
    if let Some(from) = from {
        code.push_str("    // from ");
        code.push_str(from);
    }
    match Some(doc).filter(|d| !d.is_empty()) {
        Some(doc) => lsp_types::Hover {
            contents: lsp_types::HoverContents::Markup(lsp_types::MarkupContent {
                kind: lsp_types::MarkupKind::Markdown,
                value: format!("```olang\n{}\n```\n\n{}", code, doc),
            }),
            range: None,
        },
        None => code_hover(code),
    }
}

/// Parameter-name inlay hints at call sites. The parameter lists come
/// from this file's own declarations and the help registry; arguments
/// are split at top-level commas per line, so a multi-line call hints
/// the arguments on the line the call starts on. An argument that
/// already reads as the parameter's name is not hinted.
fn inlay_hints(text: &str, range: Range) -> Vec<lsp_types::InlayHint> {
    let mut params_of: HashMap<String, Vec<String>> = HashMap::new();
    for (name, detail, _) in declarations(text) {
        if let Some(open) = detail.find('(') {
            let inner = detail[open + 1..].trim_end_matches(')');
            let ps: Vec<String> = inner
                .split(',')
                .map(|p| p.split(':').next().unwrap_or("").trim().to_string())
                .filter(|p| !p.is_empty())
                .collect();
            if !ps.is_empty() {
                params_of.insert(name, ps);
            }
        }
    }
    let registry_params = |name: &str| -> Option<Vec<String>> {
        let d = help().get_function(name)?;
        let ps: Vec<String> = d
            .parameters
            .iter()
            .map(|p| {
                p.split(&[':', ' '][..])
                    .next()
                    .unwrap_or("")
                    .trim()
                    .to_string()
            })
            .filter(|p| !p.is_empty() && p.chars().all(|c| c.is_alphanumeric() || c == '_'))
            .collect();
        if ps.is_empty() { None } else { Some(ps) }
    };

    let mut hints = Vec::new();
    for (ln, line) in text.lines().enumerate() {
        let ln = ln as u32;
        if ln < range.start.line || ln > range.end.line {
            continue;
        }
        let chars: Vec<char> = line.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            // A comment ends the scannable part of the line.
            if chars[i] == '/' && chars.get(i + 1) == Some(&'/') {
                break;
            }
            // Skip string-ish content wholesale.
            if chars[i] == '"' || chars[i] == '`' {
                let quote = chars[i];
                i += 1;
                while i < chars.len() {
                    if chars[i] == '\\' {
                        i += 2;
                        continue;
                    }
                    if chars[i] == quote {
                        break;
                    }
                    i += 1;
                }
                i += 1;
                continue;
            }
            if !(chars[i].is_ascii_lowercase() || chars[i] == '_') {
                i += 1;
                continue;
            }
            // A word — possibly dotted — possibly a call.
            let start = i;
            while i < chars.len()
                && (chars[i].is_alphanumeric() || chars[i] == '_' || chars[i] == '.')
            {
                i += 1;
            }
            if chars.get(i) != Some(&'(') {
                continue;
            }
            let callee: String = chars[start..i].iter().collect();
            let ps = params_of
                .get(callee.rsplit('.').next().unwrap_or(&callee))
                .cloned()
                .or_else(|| registry_params(&callee));
            let Some(ps) = ps else {
                continue;
            };
            // A single-parameter call reads fine bare — hints there are
            // noise (`math.sqrt(number: x)`).
            if ps.len() < 2 {
                continue;
            }
            // Split the arguments at top-level commas, this line only.
            let open = i;
            let mut depth = 1i32;
            let mut j = open + 1;
            let mut arg_starts = vec![j];
            while j < chars.len() && depth > 0 {
                match chars[j] {
                    '(' | '[' | '{' => depth += 1,
                    ')' | ']' | '}' => depth -= 1,
                    '"' | '`' => {
                        let q = chars[j];
                        j += 1;
                        while j < chars.len() && chars[j] != q {
                            if chars[j] == '\\' {
                                j += 1;
                            }
                            j += 1;
                        }
                    }
                    ',' if depth == 1 => arg_starts.push(j + 1),
                    _ => {}
                }
                j += 1;
            }
            let end = if depth == 0 { j - 1 } else { chars.len() };
            for (k, &a) in arg_starts.iter().enumerate() {
                let Some(p) = ps.get(k) else { break };
                let mut a = a;
                while a < end && chars[a] == ' ' {
                    a += 1;
                }
                if a >= end {
                    break;
                }
                // Don't hint an argument that IS the parameter name, or
                // a lambda (the arrow says everything already).
                let arg_end = arg_starts.get(k + 1).map(|n| n - 1).unwrap_or(end);
                let arg_text: String = chars[a..arg_end.min(chars.len())].iter().collect();
                let arg_text = arg_text.trim();
                if arg_text == p || arg_text.starts_with('(') && arg_text.contains("=>") {
                    continue;
                }
                hints.push(lsp_types::InlayHint {
                    position: Position {
                        line: ln,
                        character: char_to_utf16_col(line, a),
                    },
                    label: lsp_types::InlayHintLabel::String(format!("{}:", p)),
                    kind: Some(lsp_types::InlayHintKind::PARAMETER),
                    text_edits: None,
                    tooltip: None,
                    padding_left: None,
                    padding_right: Some(true),
                    data: None,
                });
            }
        }
    }
    hints
}

/// Code actions: document a declaration, and make a binding mutable
/// when the scoping pass said the assignment needs `mut`.
fn code_actions(
    text: &str,
    uri: &Uri,
    range: Range,
    diagnostics: &[Diagnostic],
) -> Vec<lsp_types::CodeActionOrCommand> {
    let mut out = Vec::new();
    let lines: Vec<&str> = text.lines().collect();

    // "Add /// documentation" on an undocumented declaration line.
    let ln = range.start.line as usize;
    if let Some(line) = lines.get(ln) {
        let t = line.trim_start();
        let is_decl = ["fn ", "share fn ", "meta fn ", "type ", "share type "]
            .iter()
            .any(|p| t.starts_with(p));
        let documented = ln > 0
            && lines
                .get(ln - 1)
                .map(|p| p.trim_start().starts_with("///"))
                .unwrap_or(false);
        if is_decl && !documented {
            let indent: String = line.chars().take_while(|c| *c == ' ').collect();
            let edit = TextEdit {
                range: Range {
                    start: Position {
                        line: ln as u32,
                        character: 0,
                    },
                    end: Position {
                        line: ln as u32,
                        character: 0,
                    },
                },
                new_text: format!("{}/// \n", indent),
            };
            out.push(action(uri, "Add /// documentation", edit, None));
        }
    }

    // "Declare with `let mut`" from the scoping diagnostic.
    for d in diagnostics {
        let msg = &d.message;
        let Some(rest) = msg.strip_prefix("cannot assign to '") else {
            continue;
        };
        let Some(name) = rest.split('\'').next() else {
            continue;
        };
        if !msg.contains("not declared mutable") {
            continue;
        }
        // The nearest `let NAME` above the assignment.
        let assign_line = d.range.start.line as usize;
        for back in (0..=assign_line.min(lines.len().saturating_sub(1))).rev() {
            // an empty document has no line 0
            let Some(&line) = lines.get(back) else {
                continue;
            };
            let t = line.trim_start();
            let pat = format!("let {}", name);
            if t.starts_with(&pat) && !t.starts_with(&format!("let mut {}", name)) {
                let col = (line.len() - t.len() + 4) as u32; // after "let "
                let edit = TextEdit {
                    range: Range {
                        start: Position {
                            line: back as u32,
                            character: col,
                        },
                        end: Position {
                            line: back as u32,
                            character: col,
                        },
                    },
                    new_text: "mut ".to_string(),
                };
                out.push(action(
                    uri,
                    &format!("Declare '{}' with `let mut`", name),
                    edit,
                    Some(d.clone()),
                ));
                break;
            }
        }
    }
    out
}

fn action(
    uri: &Uri,
    title: &str,
    edit: TextEdit,
    diagnostic: Option<Diagnostic>,
) -> lsp_types::CodeActionOrCommand {
    let mut changes = HashMap::new();
    changes.insert(uri.clone(), vec![edit]);
    lsp_types::CodeActionOrCommand::CodeAction(lsp_types::CodeAction {
        title: title.to_string(),
        kind: Some(lsp_types::CodeActionKind::QUICKFIX),
        diagnostics: diagnostic.map(|d| vec![d]),
        edit: Some(lsp_types::WorkspaceEdit {
            changes: Some(changes),
            ..Default::default()
        }),
        command: None,
        is_preferred: Some(true),
        disabled: None,
        data: None,
    })
}

/// Project-wide symbol search: every declaration in every `.ol` file
/// under the workspace root whose name contains the query.
fn workspace_symbols(
    root: Option<&std::path::Path>,
    query: &str,
) -> Vec<lsp_types::SymbolInformation> {
    let Some(root) = root else {
        return Vec::new();
    };
    let q = query.to_lowercase();
    let mut out = Vec::new();
    for file in super::discover_ol_files(root) {
        let Ok(text) = std::fs::read_to_string(&file) else {
            continue;
        };
        let Ok(uri) = Uri::from_file_path(&file) else {
            continue;
        };
        let lines: Vec<&str> = text.lines().collect();
        for (name, detail, span) in declarations(&text) {
            if !q.is_empty() && !name.to_lowercase().contains(&q) {
                continue;
            }
            let kind = symbol_kind(&detail);
            #[allow(deprecated)]
            out.push(lsp_types::SymbolInformation {
                name: name.clone(),
                kind,
                tags: None,
                deprecated: None,
                location: lsp_types::Location {
                    uri: uri.clone(),
                    range: {
                        let (l, c) = (span.0.saturating_sub(1), span.1.saturating_sub(1) as usize);
                        line_range(
                            lines.get(l as usize).copied().unwrap_or(""),
                            l,
                            c,
                            c + name.chars().count(),
                        )
                    },
                },
                container_name: file.file_name().map(|f| f.to_string_lossy().into_owned()),
            });
            if out.len() >= 128 {
                return out;
            }
        }
    }
    out
}

/// Everything `use` can name here: embedded stdlib packages, the
/// user's shelf, and `lib.<stem>` for the files beside the buffer.
fn use_completions() -> Vec<CompletionItem> {
    let mut items: Vec<CompletionItem> = Vec::new();
    for name in crate::stdlib::embedded::names() {
        items.push(CompletionItem {
            label: name.to_string(),
            kind: Some(CompletionItemKind::MODULE),
            detail: Some("embedded olang package".to_string()),
            ..Default::default()
        });
    }
    if let Ok(shelf) = crate::pkg::shelf::Shelf::load() {
        for name in shelf.libraries.keys() {
            items.push(CompletionItem {
                label: name.clone(),
                kind: Some(CompletionItemKind::MODULE),
                detail: Some("from your shelf".to_string()),
                ..Default::default()
            });
        }
    }
    if let Ok(entries) = std::fs::read_dir("lib") {
        for e in entries.flatten() {
            let p = e.path();
            if p.extension().map(|x| x == "ol").unwrap_or(false)
                && let Some(stem) = p.file_stem()
            {
                items.push(CompletionItem {
                    label: format!("lib.{}", stem.to_string_lossy()),
                    kind: Some(CompletionItemKind::MODULE),
                    detail: Some("local module".to_string()),
                    ..Default::default()
                });
            }
        }
    }
    items.sort_by(|a, b| a.label.cmp(&b.label));
    items
}

fn code_hover(detail: String) -> lsp_types::Hover {
    lsp_types::Hover {
        contents: lsp_types::HoverContents::Scalar(lsp_types::MarkedString::LanguageString(
            lsp_types::LanguageString {
                language: "olang".to_string(),
                value: detail,
            },
        )),
        range: None,
    }
}

fn help_hover(d: &crate::help::FunctionDoc) -> lsp_types::Hover {
    lsp_types::Hover {
        contents: lsp_types::HoverContents::Markup(lsp_types::MarkupContent {
            kind: lsp_types::MarkupKind::Markdown,
            value: format!(
                "```olang\n{} -> {}\n```\n\n{}",
                d.syntax, d.return_type, d.description
            ),
        }),
        range: None,
    }
}

fn definition(
    text: &str,
    pos: Position,
    doc_dir: Option<&std::path::Path>,
) -> Option<(Option<std::path::PathBuf>, Range)> {
    let (word, _) = word_at(text, pos)?;
    if let Some((n, _, span)) = declarations(text).into_iter().find(|(n, _, _)| *n == word) {
        return Some((None, span_range(text, span, n.chars().count())));
    }
    // Not declared here: jump into the module that declares it. The range
    // converts against the MODULE's text — its lines, its columns.
    for (path, src, _) in crate::tools::check::module_programs(text, doc_dir) {
        if let Some((n, _, span)) = declarations(&src).into_iter().find(|(n, _, _)| *n == word) {
            return Some((Some(path), span_range(&src, span, n.chars().count())));
        }
    }
    None
}

/// Rename: every standalone occurrence in this file. Refused for names
/// that are not the user's to change — keywords, builtins, stdlib — and
/// for invalid identifiers, with a message saying why.
fn rename(text: &str, pos: Position, new_name: &str) -> Result<Vec<TextEdit>, String> {
    let Some((word, qualified)) = word_at(text, pos) else {
        return Err("nothing to rename here".to_string());
    };
    rename_checks(&word, qualified.as_deref(), new_name, false, text)?;
    let edits: Vec<TextEdit> = occurrences(text, &word)
        .into_iter()
        .map(|range| TextEdit {
            range,
            new_text: new_name.to_string(),
        })
        .collect();
    if edits.is_empty() {
        return Err(format!("'{word}' does not occur in this file"));
    }
    Ok(edits)
}

/// A rename of a name a module shares (`rename_across`), as each file's
/// edits: `None` when the name is no shared one (this file's rename
/// serves). An open document is read as it stands; a path is said as the
/// folder opened spells it.
fn rename_across_edits(
    docs: &HashMap<Uri, String>,
    uri: &Uri,
    text: &str,
    nb: &Option<notebook::Notebook>,
    pos: Position,
    new_name: &str,
    root: Option<&std::path::Path>,
) -> Option<Result<HashMap<Uri, Vec<TextEdit>>, String>> {
    use std::path::{Path, PathBuf};
    let root = root?;
    let file = uri.to_file_path().ok()?;
    let p = pos_in(nb, pos)?;
    let line = text.split('\n').nth(p.line as usize)?;
    let col = utf16_to_char_col(line, p.character);
    let canon = |q: &Path| std::fs::canonicalize(q).unwrap_or_else(|_| q.to_path_buf());
    let open: HashMap<PathBuf, (&Uri, &String)> = docs
        .iter()
        .filter_map(|(u, t)| Some((canon(&u.to_file_path().ok()?), (u, t))))
        .collect();
    let raw_of = |q: &Path| -> Option<String> {
        match open.get(q) {
            Some((_, t)) => Some((*t).clone()),
            None => std::fs::read_to_string(q).ok(),
        }
    };
    let is_nb = |q: &Path| q.extension().is_some_and(|e| e == "olmd");
    let read = |q: &Path| -> Option<String> {
        let raw = raw_of(q)?;
        Some(if is_nb(q) {
            notebook::read(&raw).program
        } else {
            raw
        })
    };
    let files = super::discover_sources(root);
    let found = super::rename_across::rename_across(&file, text, p.line, col, root, &files, &read)?;
    let name = word_at(text, p).map(|(w, _)| w)?;
    let croot = canon(root);
    Some(found.map(|by_file| {
        let mut out: HashMap<Uri, Vec<TextEdit>> = HashMap::new();
        for (path, places) in by_file {
            // the client's own spelling: an open document's uri, else the
            // path under the folder as it was opened
            let target = match open.get(&path) {
                Some((u, _)) => (*u).clone(),
                None => {
                    let spelled = path
                        .strip_prefix(&croot)
                        .map(|rest| root.join(rest))
                        .unwrap_or_else(|_| path.clone());
                    match Uri::from_file_path(&spelled) {
                        Ok(u) => u,
                        Err(_) => continue,
                    }
                }
            };
            let Some(raw) = raw_of(&path) else { continue };
            let book = if is_nb(&path) {
                Some(notebook::read(&raw))
            } else {
                None
            };
            let program = book.as_ref().map(|n| n.program.clone()).unwrap_or(raw);
            let lines: Vec<&str> = program.split('\n').collect();
            let mut edits: Vec<TextEdit> = places
                .iter()
                .filter_map(|&(l, a, b)| {
                    let r = line_range(lines.get(l as usize)?, l, a, b);
                    Some(TextEdit {
                        range: range_out(&book, r)?,
                        new_text: new_name.to_string(),
                    })
                })
                .collect();
            if let Some(n) = &book {
                edits.extend(
                    n.prose_occurrences(&name)
                        .into_iter()
                        .map(|range| TextEdit {
                            range,
                            new_text: new_name.to_string(),
                        }),
                );
            }
            edits.sort_by_key(|e| (e.range.start.line, e.range.start.character));
            edits.dedup_by(|a, b| a.range == b.range);
            if !edits.is_empty() {
                out.insert(target, edits);
            }
        }
        out
    }))
}

/// Whether `word` may become `new_name`: never a keyword, never a
/// standard-library name the program does not bind itself (`bound`), and
/// the new name an identifier.
/// What a rename at `pos` would rename (`textDocument/prepareRename`): the
/// name's range there, or why there is nothing to rename.
fn prepare_rename(text: &str, pos: Position) -> Result<lsp_types::Range, String> {
    let Some((word, qualified)) = word_at(text, pos) else {
        return Err("nothing to rename here".to_string());
    };
    if qualified.is_some() || KEYWORDS.contains(&word.as_str()) {
        return Err(format!("'{word}' cannot be renamed"));
    }
    occurrences(text, &word)
        .into_iter()
        .find(|r| {
            r.start.line == pos.line
                && r.start.character <= pos.character
                && pos.character <= r.end.character
        })
        .ok_or_else(|| "nothing to rename here".to_string())
}

fn rename_checks(
    word: &str,
    qualified: Option<&str>,
    new_name: &str,
    bound: bool,
    text: &str,
) -> Result<(), String> {
    if qualified.is_some() || (!bound && help().get_function(word).is_some()) {
        return Err(format!(
            "'{word}' is a standard-library name — it cannot be renamed"
        ));
    }
    if KEYWORDS.contains(&word) {
        return Err(format!("'{word}' is a keyword"));
    }
    let valid = new_name
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic())
        && new_name.chars().all(|c| c.is_alphanumeric() || c == '_')
        && !new_name.starts_with('_');
    if !valid {
        return Err(format!(
            "'{new_name}' is not a valid olang identifier (letter first, then letters, digits, _)"
        ));
    }
    // The new name may not be one the language or the standard library
    // gives, nor one the file already uses: every reference that sees it
    // would read the renamed binding, or the program stop parsing
    // (`let let = 10`, `fn g(y) = y + y`; OL-353).
    if KEYWORDS.contains(&new_name) {
        return Err(format!("'{new_name}' is a keyword"));
    }
    if crate::stdlib::get_stdlib().contains_key(new_name) || help().get_function(new_name).is_some()
    {
        return Err(format!(
            "'{new_name}' is a standard-library name: renaming to it would shadow it"
        ));
    }
    if new_name != word && !occurrences(text, new_name).is_empty() {
        return Err(format!(
            "'{new_name}' is already a name in this file: renaming '{word}' to it would capture it"
        ));
    }
    Ok(())
}

// ── signature help ──────────────────────────────────────────────────
/// The callee and active-parameter index for the innermost unclosed call
/// at the cursor, then its signature from a local declaration or the
/// registry.
/// The innermost call left open at the cursor on its line: the callee's
/// text (`ods.rolling`, `s.rolling`) and how many top-level commas the
/// cursor is past.
fn open_call(text: &str, pos: Position) -> Option<(String, u32)> {
    let line = text.lines().nth(pos.line as usize)?;
    let chars: Vec<char> = line.chars().collect();
    let cursor = utf16_to_char_col(line, pos.character).min(chars.len());
    let mut depth = 0i32;
    let mut commas = 0u32;
    let mut open = None;
    let mut in_str = false;
    for i in (0..cursor).rev() {
        let c = chars[i];
        if in_str {
            if c == '"' {
                in_str = false;
            }
            continue;
        }
        match c {
            '"' => in_str = true,
            ')' | ']' => depth += 1,
            '[' => depth -= 1,
            ',' if depth == 0 => commas += 1,
            '(' => {
                if depth == 0 {
                    open = Some(i);
                    break;
                }
                depth -= 1;
            }
            _ => {}
        }
    }
    let open = open?;
    let mut end = open;
    while end > 0 && chars[end - 1] == ' ' {
        end -= 1;
    }
    let mut start = end;
    while start > 0
        && (chars[start - 1].is_alphanumeric()
            || chars[start - 1] == '_'
            || chars[start - 1] == '.')
    {
        start -= 1;
    }
    (start < end).then(|| (chars[start..end].iter().collect(), commas))
}

/// The native type a receiver expression is (`s`, `f["a"]`,
/// `f.sort_by("x")`), as the checker infers it from the lines above the
/// cursor; a `learn` fit is a Model. `(home module, type)`.
fn receiver_native(text: &str, line: u32, receiver: &str) -> Option<(&'static str, &'static str)> {
    let above: Vec<&str> = text.lines().take(line as usize).collect();
    // A fit: `let fit = learn.linear(…)` (a map whose model is native).
    if receiver.chars().all(|c| c.is_alphanumeric() || c == '_') {
        let needle = format!("let {} = ", receiver);
        if let Some(init) = above
            .iter()
            .rev()
            .find_map(|l| l.trim_start().strip_prefix(needle.as_str()))
            && let Some(call) = init.split('(').next()
            && crate::native_sig::returns(call.trim(), None) == Some("Model")
        {
            return Some(("learn", "Model"));
        }
    }
    let tail = format!("\nlet __lsp_receiver = {}\n", receiver);
    let parser = OlangParser::new();
    let program = match parser.parse_raw(&(above.join("\n") + &tail)) {
        Ok(p) => p,
        // A line above is being edited too: the lines that parse alone.
        Err(_) => {
            let kept: Vec<&str> = above
                .iter()
                .copied()
                .filter(|l| parser.parse_raw(l).is_ok())
                .collect();
            parser.parse_raw(&(kept.join("\n") + &tail)).ok()?
        }
    };
    let line = crate::tools::check::hover_types(&program).remove("__lsp_receiver")?;
    let kind = line.rsplit(": ").next()?.trim();
    let kind = [
        "Series",
        "Frame",
        "Date",
        "Reader",
        "GroupBy",
        "Rng",
        "HoltWinters",
        "Matrix",
    ]
    .into_iter()
    .find(|k| *k == kind)?;
    Some((crate::native_sig::home_of(kind)?, kind))
}

/// After `value.` on a native value: its methods (`s.` lists `fill_null`,
/// `rolling`, `sum`, …), each with its signature.
fn native_method_completions(text: &str, pos: Position) -> Option<Vec<CompletionItem>> {
    let prefix = text_before(text, pos);
    let ctx = crate::tools::fields::context(&prefix)?;
    if ctx.quoted {
        return None;
    }
    if MODULES.contains(&ctx.receiver.as_str()) || USE_MODULES.contains(&ctx.receiver.as_str()) {
        return None;
    }
    let (home, kind) = receiver_native(text, pos.line, &ctx.receiver)?;
    let mut items: Vec<CompletionItem> = crate::native_sig::methods_of(home, kind)
        .into_iter()
        .map(|full| {
            let name = full.rsplit('.').next().unwrap_or(full).to_string();
            let doc = help().get_function(full);
            CompletionItem {
                label: name.clone(),
                kind: Some(CompletionItemKind::METHOD),
                detail: Some(method_display(full)),
                documentation: doc.map(doc_markup),
                insert_text: Some(name),
                ..Default::default()
            }
        })
        .collect();
    // A Frame's columns read as fields too (`f.price`).
    if kind == "Frame" {
        let columns = data_completions(
            text,
            pos,
            &crate::tools::fields::Context {
                want: crate::tools::fields::Want::Columns,
                ..ctx
            },
        );
        items.extend(columns);
    }
    Some(items)
}

/// A method's signature as its call reads: the receiver left out.
fn method_display(full: &str) -> String {
    let Some(sig) = crate::native_sig::sig(full) else {
        return full.to_string();
    };
    let shown = sig.display();
    let name = full.rsplit('.').next().unwrap_or(full);
    let params = shown.split_once('(').map(|(_, p)| p).unwrap_or("");
    let params = params
        .split_once(", ")
        .map(|(_, rest)| rest.to_string())
        .unwrap_or_else(|| ")".to_string());
    format!(".{}({}", name, params)
}

/// The native builtin an open call names: `module.f(` or `value.m(` on a
/// native value, with whether the receiver counts as its first argument.
fn native_callee(
    text: &str,
    line: u32,
    callee: &str,
) -> Option<(&'static crate::native_sig::Sig, bool)> {
    if let Some(sig) = crate::native_sig::sig(callee) {
        return Some((sig, false));
    }
    let (receiver, method) = callee.rsplit_once('.')?;
    let (home, kind) = receiver_native(text, line, receiver)?;
    let full = crate::native_sig::method_target(home, kind, method)?;
    Some((crate::native_sig::sig(full)?, true))
}

/// Inside a native builtin's call: its parameter names as `name:`, those
/// the call has not given yet.
fn named_arg_completions(text: &str, pos: Position) -> Vec<CompletionItem> {
    let Some((callee, commas)) = open_call(text, pos) else {
        return Vec::new();
    };
    let Some((sig, method)) = native_callee(text, pos.line, &callee) else {
        return Vec::new();
    };
    let line = text.lines().nth(pos.line as usize).unwrap_or("");
    let written: String = line
        .chars()
        .take(utf16_to_char_col(line, pos.character))
        .collect();
    let args = written
        .rsplit_once(&format!("{}(", callee))
        .map(|(_, a)| a)
        .unwrap_or("");
    // the parameters before the cursor's position were given by position
    // (unless a name came first)
    let by_position = if args.contains(':') {
        0
    } else {
        commas as usize
    };
    sig.names()
        .into_iter()
        .skip(usize::from(method) + by_position)
        .filter(|n| !args.contains(&format!("{}:", n)))
        .map(|n| CompletionItem {
            label: format!("{}:", n),
            kind: Some(CompletionItemKind::PROPERTY),
            detail: Some(sig.display()),
            insert_text: Some(format!("{}: ", n)),
            sort_text: Some(format!("0{}", n)),
            ..Default::default()
        })
        .collect()
}

fn signature_help(
    text: &str,
    pos: Position,
    doc_dir: Option<&std::path::Path>,
) -> Option<lsp_types::SignatureHelp> {
    // A native builtin, or a native value's method: its signature names
    // every parameter and option (`native_sig`).
    if let Some((callee, commas)) = open_call(text, pos)
        && let Some((sig, method)) = native_callee(text, pos.line, &callee)
    {
        let label = if method {
            method_display(sig.full)
        } else {
            sig.display()
        };
        let names: Vec<&str> = sig.names().into_iter().skip(usize::from(method)).collect();
        let params = names
            .iter()
            .map(|n| lsp_types::ParameterInformation {
                label: lsp_types::ParameterLabel::Simple(n.to_string()),
                documentation: None,
            })
            .collect();
        let doc = help().get_function(sig.full).map(|d| {
            lsp_types::Documentation::MarkupContent(lsp_types::MarkupContent {
                kind: lsp_types::MarkupKind::Markdown,
                value: d.description.clone(),
            })
        });
        return Some(lsp_types::SignatureHelp {
            signatures: vec![lsp_types::SignatureInformation {
                label,
                documentation: doc,
                parameters: Some(params),
                active_parameter: Some(commas),
            }],
            active_signature: Some(0),
            active_parameter: Some(commas),
        });
    }
    let line = text.lines().nth(pos.line as usize)?;
    let chars: Vec<char> = line.chars().collect();
    let cursor = utf16_to_char_col(line, pos.character).min(chars.len());

    // Walk back to the innermost unmatched '(' on this line, counting
    // top-level commas for the active parameter.
    let mut depth = 0i32;
    let mut commas = 0u32;
    let mut open = None;
    let mut in_str = false;
    for i in (0..cursor).rev() {
        let c = chars[i];
        if in_str {
            if c == '"' {
                in_str = false;
            }
            continue;
        }
        match c {
            '"' => in_str = true,
            ')' | ']' => depth += 1,
            '[' => depth -= 1,
            ',' if depth == 0 => commas += 1,
            '(' => {
                if depth == 0 {
                    open = Some(i);
                    break;
                }
                depth -= 1;
            }
            _ => {}
        }
    }
    let open = open?;
    // The callee name (possibly module-qualified) just before the paren.
    let mut end = open;
    while end > 0 && chars[end - 1] == ' ' {
        end -= 1;
    }
    let mut start = end;
    while start > 0
        && (chars[start - 1].is_alphanumeric()
            || chars[start - 1] == '_'
            || chars[start - 1] == '.')
    {
        start -= 1;
    }
    if start == end {
        return None;
    }
    let callee: String = chars[start..end].iter().collect();

    let (label, doc) = if let Some(d) = help().get_function(&callee) {
        (
            format!("{} -> {}", d.syntax, d.return_type),
            Some(d.description.clone()),
        )
    } else {
        let bare = callee.rsplit('.').next().unwrap_or(&callee);
        // declared here, or in a module this file uses (as definition
        // finds it: `use lib.util { greet }` and then `greet(`)
        let here = declarations(text).into_iter().find(|(n, _, _)| n == bare);
        let detail = match here {
            Some((_, detail, _)) => detail,
            None => crate::tools::check::module_programs(text, doc_dir)
                .into_iter()
                .find_map(|(_, src, _)| {
                    declarations(&src)
                        .into_iter()
                        .find(|(n, _, _)| n == bare)
                        .map(|(_, d, _)| d)
                })?,
        };
        (detail, None)
    };

    // Parameters from the label's parenthesized list.
    let params: Vec<lsp_types::ParameterInformation> = label
        .split_once('(')
        .and_then(|(_, rest)| rest.rsplit_once(')'))
        .map(|(inner, _)| {
            inner
                .split(',')
                .map(|p| p.trim())
                .filter(|p| !p.is_empty())
                .map(|p| lsp_types::ParameterInformation {
                    label: lsp_types::ParameterLabel::Simple(p.to_string()),
                    documentation: None,
                })
                .collect()
        })
        .unwrap_or_default();

    Some(lsp_types::SignatureHelp {
        signatures: vec![lsp_types::SignatureInformation {
            label,
            documentation: doc.map(|d| {
                lsp_types::Documentation::MarkupContent(lsp_types::MarkupContent {
                    kind: lsp_types::MarkupKind::Markdown,
                    value: d,
                })
            }),
            parameters: Some(params),
            active_parameter: Some(commas),
        }],
        active_signature: Some(0),
        active_parameter: Some(commas),
    })
}

// ── formatting ──────────────────────────────────────────────────────
fn format_edits(text: &str) -> Vec<TextEdit> {
    let formatted = crate::tools::fmt::format_source(text);
    if formatted == text {
        return Vec::new();
    }
    // Replace the whole document: end position is the true end of text,
    // not one line past it.
    let line_count = text.split('\n').count() as u32;
    let last = text.split('\n').next_back().unwrap_or("");
    vec![TextEdit {
        range: Range::new(
            Position::new(0, 0),
            Position::new(
                line_count.saturating_sub(1),
                char_to_utf16_col(last, last.chars().count()),
            ),
        ),
        new_text: formatted,
    }]
}

/// A declaration's symbol kind from its detail (`fn f(a)`, `share fn f(a)`,
/// `type T`, `let x`): the word after `share ` decides (OL-332: every
/// `share fn` came back VARIABLE).
fn symbol_kind(detail: &str) -> lsp_types::SymbolKind {
    let d = detail.strip_prefix("share ").unwrap_or(detail);
    if d.starts_with("fn ") || d.starts_with("meta fn ") {
        lsp_types::SymbolKind::FUNCTION
    } else if d.starts_with("type ") {
        lsp_types::SymbolKind::STRUCT
    } else {
        lsp_types::SymbolKind::VARIABLE
    }
}

#[cfg(test)]
mod symbol_kind_tests {
    use lsp_types::SymbolKind;

    #[test]
    fn a_shared_declaration_has_its_own_kind() {
        assert_eq!(
            super::symbol_kind("share fn up_vcmp(a, b)"),
            SymbolKind::FUNCTION
        );
        assert_eq!(super::symbol_kind("fn f(a)"), SymbolKind::FUNCTION);
        assert_eq!(
            super::symbol_kind("share meta fn m(x)"),
            SymbolKind::FUNCTION
        );
        assert_eq!(super::symbol_kind("share type Point"), SymbolKind::STRUCT);
        assert_eq!(super::symbol_kind("share let LIMIT"), SymbolKind::VARIABLE);
        assert_eq!(super::symbol_kind("let x"), SymbolKind::VARIABLE);
    }
}

#[cfg(test)]
mod rename_tests {
    use lsp_types::Position;

    /// `text` with the rename at `(line, character)` to `new` applied.
    fn renamed(text: &str, line: u32, character: u32, new: &str) -> String {
        let mut edits = super::rename_in(text, &None, Position::new(line, character), new)
            .unwrap_or_else(|e| panic!("refused: {e}"));
        edits.sort_by_key(|e| std::cmp::Reverse((e.range.start.line, e.range.start.character)));
        let mut lines: Vec<String> = text.split('\n').map(String::from).collect();
        for e in edits {
            assert_eq!(e.range.start.line, e.range.end.line);
            let l = &mut lines[e.range.start.line as usize];
            let chars: Vec<char> = l.chars().collect();
            let (a, b) = (
                e.range.start.character as usize,
                e.range.end.character as usize,
            );
            *l = chars[..a].iter().collect::<String>()
                + &e.new_text
                + &chars[b..].iter().collect::<String>();
        }
        lines.join("\n")
    }

    #[test]
    fn a_field_shorthand_keeps_its_field() {
        // renamed to `{ y }`, the pattern read the field `y`: the object
        // has none, and the program stopped (1.1.2)
        assert_eq!(
            renamed("let o = { x: 1 }\nlet { x } = o\nprintln(x)\n", 2, 8, "y"),
            "let o = { x: 1 }\nlet { x: y } = o\nprintln(y)\n"
        );
        assert_eq!(
            renamed("fn f({ a, b }) = a + b\n", 0, 17, "c"),
            "fn f({ a: c, b }) = c + b\n"
        );
        assert_eq!(
            renamed(
                "type P = struct { x: Int }\nlet P { x } = P { x: 1 }\nprintln(x)\n",
                1,
                8,
                "y"
            ),
            "type P = struct { x: Int }\nlet P { x: y } = P { x: 1 }\nprintln(y)\n"
        );
        assert_eq!(
            renamed(
                "fn k(o) = match o { { kind } => kind, _ => 0 }\n",
                0,
                32,
                "k2"
            ),
            "fn k(o) = match o { { kind: k2 } => k2, _ => 0 }\n"
        );
        // a field's own name is no binding: `{ x: v }` renames `v` alone
        assert_eq!(
            renamed("let { x: v } = { x: 1 }\nprintln(v)\n", 1, 8, "w"),
            "let { x: w } = { x: 1 }\nprintln(w)\n"
        );
    }

    #[test]
    fn a_parameter_s_named_arguments_are_renamed_with_it() {
        // renamed alone, `area(w: 2)` named a parameter no longer there
        let src = "fn area(w, h = 1) = w * h\nprintln(area(w: 2, h: 3))\nprintln(area(2))\n";
        let out =
            "fn area(width, h = 1) = width * h\nprintln(area(width: 2, h: 3))\nprintln(area(2))\n";
        assert_eq!(renamed(src, 0, 8, "width"), out);
        // from the call's key too
        assert_eq!(renamed(src, 1, 13, "width"), out);
        // another function's `w` and a record's key are not the parameter
        let src = "fn area(w) = w\nfn other(w) = w\nprintln(other(w: 1))\nprintln({ w: 2 })\n";
        assert_eq!(
            renamed(src, 0, 8, "v"),
            "fn area(v) = v\nfn other(w) = w\nprintln(other(w: 1))\nprintln({ w: 2 })\n"
        );
    }
}
