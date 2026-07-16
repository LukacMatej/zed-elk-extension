use lsp_types::{Position, Range};

/// One `###`-delimited block in an `.elk` file.
pub struct Block {
    /// 0-indexed, inclusive: first line of this block's content.
    pub start_line: usize,
    /// 0-indexed, exclusive: one past the last line of this block
    /// (i.e. the line index of the next `###` separator, or EOF).
    pub end_line: usize,
}

/// A parsed request pulled out of a block: the method/path line plus
/// whatever JSON body follows, ignoring any previously-inserted
/// `#`-prefixed response comments.
pub struct ParsedRequest {
    pub method: String,
    pub path: String,
    pub body: Option<String>,
    /// Line index (within the whole document) of the last line that is
    /// part of the actual request (method line or last body line).
    pub last_request_line: usize,
}

pub fn split_lines(text: &str) -> Vec<&str> {
    text.lines().collect()
}

/// Splits the document into blocks on lines that are exactly `###`
/// (optionally followed by a title, e.g. `### list red indices`).
pub fn parse_blocks(text: &str) -> Vec<Block> {
    let lines = split_lines(text);
    let mut blocks = Vec::new();
    let mut current_start = 0usize;

    for (i, line) in lines.iter().enumerate() {
        if line.trim_start().starts_with("###") {
            if i > current_start {
                blocks.push(Block { start_line: current_start, end_line: i });
            }
            current_start = i + 1;
        }
    }
    if current_start < lines.len() {
        blocks.push(Block { start_line: current_start, end_line: lines.len() });
    }
    blocks
}

/// Finds the block whose range contains `line`, if any.
pub fn block_at_line(text: &str, line: usize) -> Option<Block> {
    parse_blocks(text).into_iter().find(|b| line >= b.start_line && line < b.end_line)
}

/// Extracts method/path/body from a block, ignoring any `#`-comment
/// response section previously written into the block.
pub fn parse_request(text: &str, block: &Block) -> Option<ParsedRequest> {
    let lines = split_lines(text);
    let block_lines = &lines[block.start_line..block.end_line];

    // Find the request line: first non-blank, non-comment line, expected
    // to look like "METHOD /path".
    let mut req_line_idx_in_block = None;
    for (i, l) in block_lines.iter().enumerate() {
        let t = l.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        req_line_idx_in_block = Some(i);
        break;
    }
    let req_line_idx_in_block = req_line_idx_in_block?;
    let req_line = block_lines[req_line_idx_in_block].trim();
    let mut parts = req_line.splitn(2, char::is_whitespace);
    let method = parts.next()?.to_uppercase();
    let path = parts.next()?.trim().to_string();

    // Body: everything after the request line, up to (but not including)
    // the trailing response-comment tail, joined back together.
    let mut last_content_idx = req_line_idx_in_block;
    let mut body_lines: Vec<&str> = Vec::new();
    for (i, l) in block_lines.iter().enumerate().skip(req_line_idx_in_block + 1) {
        let t = l.trim();
        if t.starts_with('#') {
            continue; // part of a previous response, skip
        }
        body_lines.push(l);
        if !t.is_empty() {
            last_content_idx = i;
        }
    }
    // Trim trailing blank lines from the body.
    while matches!(body_lines.last(), Some(l) if l.trim().is_empty()) {
        body_lines.pop();
    }
    let body = if body_lines.is_empty() {
        None
    } else {
        Some(body_lines.join("\n"))
    };

    Some(ParsedRequest {
        method,
        path,
        body,
        last_request_line: block.start_line + last_content_idx,
    })
}

/// Range covering everything after the request (previous response comment
/// block, if any) through the end of the block — this is what gets
/// replaced when a fresh response is written back.
pub fn response_replace_range(block: &Block, last_request_line: usize) -> Range {
    Range {
        start: Position { line: (last_request_line + 1) as u32, character: 0 },
        end: Position { line: block.end_line as u32, character: 0 },
    }
}
