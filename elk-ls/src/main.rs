mod catalog;
mod document;
mod elk_client;

use elk_client::{Config, ElkClient};
use lsp_server::{Connection, ExtractError, Message, Request, RequestId, Response};
use lsp_types::{
    CodeLens, Command, CompletionItem, CompletionItemKind, CompletionParams, Hover,
    HoverContents, HoverParams, HoverProviderCapability, InitializeParams, MarkupContent,
    MarkupKind, Position, Range, ServerCapabilities, TextDocumentSyncCapability,
    TextDocumentSyncKind, TextEdit, Url, WorkDoneProgressOptions,
};
use lsp_types::request::{ApplyWorkspaceEdit, Request as LspRequestTrait};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// Everything the server needs across requests: open document text, plus
/// a (lazily built) client for talking to the configured ELK cluster.
struct State {
    documents: HashMap<Url, String>,
    client: Option<ElkClient>,
    indices_cache: Vec<String>,
}

fn main() -> anyhow::Result<()> {
    eprintln!("elk-ls: starting");
    let (connection, io_threads) = Connection::stdio();

    let server_capabilities = serde_json::to_value(ServerCapabilities {
        text_document_sync: Some(TextDocumentSyncCapability::Kind(TextDocumentSyncKind::FULL)),
        completion_provider: Some(lsp_types::CompletionOptions {
            trigger_characters: Some(vec!["/".into(), "\"".into()]),
            ..Default::default()
        }),
        hover_provider: Some(HoverProviderCapability::Simple(true)),
        code_lens_provider: Some(lsp_types::CodeLensOptions { resolve_provider: Some(false) }),
        execute_command_provider: Some(lsp_types::ExecuteCommandOptions {
            commands: vec!["elk.sendRequest".to_string()],
            work_done_progress_options: WorkDoneProgressOptions::default(),
        }),
        ..Default::default()
    })?;

    let initialize_params = connection.initialize(server_capabilities)?;
    let initialize_params: InitializeParams = serde_json::from_value(initialize_params)?;

    let config: Config = initialize_params
        .initialization_options
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default();

    let client = ElkClient::new(config).ok();
    let state = Arc::new(Mutex::new(State {
        documents: HashMap::new(),
        client,
        indices_cache: Vec::new(),
    }));

    main_loop(&connection, state)?;
    io_threads.join()?;
    eprintln!("elk-ls: shut down");
    Ok(())
}

fn main_loop(connection: &Connection, state: Arc<Mutex<State>>) -> anyhow::Result<()> {
    for msg in &connection.receiver {
        match msg {
            Message::Request(req) => {
                if connection.handle_shutdown(&req)? {
                    return Ok(());
                }
                handle_request(connection, &state, req)?;
            }
            Message::Notification(not) => handle_notification(&state, not),
            Message::Response(_) => {}
        }
    }
    Ok(())
}

fn cast<R>(req: Request) -> Result<(RequestId, R::Params), ExtractError<Request>>
where
    R: LspRequestTrait,
    R::Params: serde::de::DeserializeOwned,
{
    req.extract(R::METHOD)
}

fn handle_request(
    connection: &Connection,
    state: &Arc<Mutex<State>>,
    req: Request,
) -> anyhow::Result<()> {
    use lsp_types::request as R;

    let req = match cast::<R::Completion>(req) {
        Ok((id, params)) => {
            let items = handle_completion(state, params);
            connection.sender.send(Message::Response(Response::new_ok(id, items)))?;
            return Ok(());
        }
        Err(ExtractError::MethodMismatch(req)) => req,
        Err(e) => return Err(e.into()),
    };

    let req = match cast::<R::HoverRequest>(req) {
        Ok((id, params)) => {
            let hover = handle_hover(state, params);
            connection.sender.send(Message::Response(Response::new_ok(id, hover)))?;
            return Ok(());
        }
        Err(ExtractError::MethodMismatch(req)) => req,
        Err(e) => return Err(e.into()),
    };

    let req = match cast::<R::CodeLensRequest>(req) {
        Ok((id, params)) => {
            let lenses = handle_code_lens(state, params);
            connection.sender.send(Message::Response(Response::new_ok(id, lenses)))?;
            return Ok(());
        }
        Err(ExtractError::MethodMismatch(req)) => req,
        Err(e) => return Err(e.into()),
    };

    match cast::<R::ExecuteCommand>(req) {
        Ok((id, params)) => {
            handle_execute_command(connection, state, id, params)?;
        }
        Err(ExtractError::MethodMismatch(_)) => {}
        Err(e) => return Err(e.into()),
    }

    Ok(())
}

fn handle_notification(state: &Arc<Mutex<State>>, not: lsp_server::Notification) {
    use lsp_types::notification as N;
    use lsp_types::notification::Notification as _;

    match not.method.as_str() {
        N::DidOpenTextDocument::METHOD => {
            if let Ok(p) = serde_json::from_value::<lsp_types::DidOpenTextDocumentParams>(not.params) {
                let mut s = state.lock().unwrap();
                s.documents.insert(p.text_document.uri, p.text_document.text);
            }
        }
        N::DidChangeTextDocument::METHOD => {
            if let Ok(p) = serde_json::from_value::<lsp_types::DidChangeTextDocumentParams>(not.params) {
                let mut s = state.lock().unwrap();
                // We requested FULL sync, so the last change event has the whole text.
                if let Some(change) = p.content_changes.into_iter().last() {
                    s.documents.insert(p.text_document.uri, change.text);
                }
            }
        }
        N::DidCloseTextDocument::METHOD => {
            if let Ok(p) = serde_json::from_value::<lsp_types::DidCloseTextDocumentParams>(not.params) {
                let mut s = state.lock().unwrap();
                s.documents.remove(&p.text_document.uri);
            }
        }
        _ => {}
    }
}

fn handle_completion(state: &Arc<Mutex<State>>, params: CompletionParams) -> Vec<CompletionItem> {
    let uri = params.text_document_position.text_document.uri;
    let pos = params.text_document_position.position;
    let mut items = Vec::new();

    let mut s = state.lock().unwrap();
    let text = match s.documents.get(&uri) {
        Some(t) => t.clone(),
        None => return items,
    };

    let lines: Vec<&str> = text.lines().collect();
    let line_text = lines.get(pos.line as usize).copied().unwrap_or("");
    let is_request_line_start = line_text.trim().is_empty()
        || catalog::HTTP_METHODS.iter().any(|m| m.starts_with(&line_text.trim().to_uppercase()));

    if is_request_line_start {
        for m in catalog::HTTP_METHODS {
            items.push(CompletionItem {
                label: m.to_string(),
                kind: Some(CompletionItemKind::KEYWORD),
                ..Default::default()
            });
        }
        for e in catalog::ENDPOINTS {
            items.push(CompletionItem {
                label: format!("{} {}", e.method, e.path),
                insert_text: Some(format!("{} {}", e.method, e.path)),
                kind: Some(CompletionItemKind::SNIPPET),
                detail: Some(e.summary.to_string()),
                ..Default::default()
            });
        }
    } else {
        // Inside a body / path — offer live index names as a convenience.
        // Refresh the cache lazily and cheaply (best-effort; ignore errors
        // so completion never blocks on a slow/unreachable cluster).
        if s.indices_cache.is_empty() {
            if let Some(client) = &s.client {
                if let Ok(idx) = client.list_indices() {
                    s.indices_cache = idx;
                }
            }
        }
        for idx in &s.indices_cache {
            items.push(CompletionItem {
                label: idx.clone(),
                kind: Some(CompletionItemKind::VALUE),
                ..Default::default()
            });
        }
    }

    items
}

fn handle_hover(state: &Arc<Mutex<State>>, params: HoverParams) -> Option<Hover> {
    let uri = params.text_document_position_params.text_document.uri;
    let pos = params.text_document_position_params.position;
    let s = state.lock().unwrap();
    let text = s.documents.get(&uri)?;
    let block = document::block_at_line(text, pos.line as usize)?;
    let req = document::parse_request(text, &block)?;
    let doc = catalog::lookup(&req.method, &req.path)?;

    Some(Hover {
        contents: HoverContents::Markup(MarkupContent {
            kind: MarkupKind::Markdown,
            value: format!("**{} {}**\n\n{}", doc.method, doc.path, doc.summary),
        }),
        range: None,
    })
}

fn handle_code_lens(state: &Arc<Mutex<State>>, params: lsp_types::CodeLensParams) -> Vec<CodeLens> {
    let uri = params.text_document.uri;
    let s = state.lock().unwrap();
    let text = match s.documents.get(&uri) {
        Some(t) => t,
        None => return Vec::new(),
    };

    document::parse_blocks(text)
        .into_iter()
        .filter_map(|block| {
            // Only emit a lens if the block actually parses as a request
            // (skips blank trailing blocks, stray comments, etc.).
            document::parse_request(text, &block)?;
            let range = Range {
                start: Position { line: block.start_line as u32, character: 0 },
                end: Position { line: block.start_line as u32, character: 0 },
            };
            Some(CodeLens {
                range,
                command: Some(Command {
                    title: "▶ Send Request".to_string(),
                    command: "elk.sendRequest".to_string(),
                    arguments: Some(vec![serde_json::json!({
                        "uri": uri.to_string(),
                        "line": block.start_line,
                    })]),
                }),
                data: None,
            })
        })
        .collect()
}

fn handle_execute_command(
    connection: &Connection,
    state: &Arc<Mutex<State>>,
    id: RequestId,
    params: lsp_types::ExecuteCommandParams,
) -> anyhow::Result<()> {
    if params.command != "elk.sendRequest" {
        connection.sender.send(Message::Response(Response::new_ok(id, serde_json::Value::Null)))?;
        return Ok(());
    }

    let arg = params.arguments.into_iter().next().unwrap_or_default();
    let uri: Url = arg.get("uri").and_then(|v| v.as_str()).and_then(|s| s.parse().ok())
        .ok_or_else(|| anyhow::anyhow!("missing uri"))?;
    let line = arg.get("line").and_then(|v| v.as_u64()).unwrap_or(0) as usize;

    let edit = {
        let s = state.lock().unwrap();
        let text = s.documents.get(&uri).cloned().ok_or_else(|| anyhow::anyhow!("document not open"))?;
        let block = document::block_at_line(&text, line).ok_or_else(|| anyhow::anyhow!("no block at line"))?;
        let parsed = document::parse_request(&text, &block).ok_or_else(|| anyhow::anyhow!("could not parse request"))?;

        let client = s.client.as_ref().ok_or_else(|| anyhow::anyhow!("elk-ls has no cluster configured"))?;
        let result = client.execute(&parsed.method, &parsed.path, parsed.body.as_deref());

        let response_text = match result {
            Ok(r) => format!(
                "\n### Response ({} — {}ms)\n{}\n",
                r.status,
                r.duration.as_millis(),
                r.body_pretty.lines().map(|l| format!("# {l}")).collect::<Vec<_>>().join("\n"),
            ),
            Err(e) => format!("\n### Error\n# {e}\n"),
        };

        let range = document::response_replace_range(&block, parsed.last_request_line);
        TextEdit { range, new_text: response_text }
    };

    let mut changes = HashMap::new();
    changes.insert(uri, vec![edit]);
    let workspace_edit = lsp_types::WorkspaceEdit { changes: Some(changes), ..Default::default() };

    let apply_id = RequestId::from(format!("apply-edit-{}", id));
    let apply_req = Request::new(
        apply_id,
        ApplyWorkspaceEdit::METHOD.to_string(),
        lsp_types::ApplyWorkspaceEditParams { label: Some("ELK response".into()), edit: workspace_edit },
    );
    connection.sender.send(Message::Request(apply_req))?;
    connection.sender.send(Message::Response(Response::new_ok(id, serde_json::Value::Null)))?;
    Ok(())
}
