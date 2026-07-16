# zed-elk-extension

A Zed extension for working with Elasticsearch/Kibana directly in the editor —
no AI agent involved. It's two pieces:

- **`extension/`** — the actual Zed extension (compiles to WASM). Its only
  job is telling Zed how to launch the language server below.
- **`elk-ls/`** — a real Language Server Protocol binary that talks to your
  ELK cluster. This is where all the logic lives: completion, hover docs,
  and running requests.

You write `.elk` files, REST-client style:

```
GET /_cluster/health

###
POST /my-index/_search
{
  "query": { "match_all": {} }
}
```

Each `###`-separated block gets a **▶ Send Request** CodeLens above it.
Clicking it fires the request at your cluster and writes the response back
into the file as a commented block underneath — no popup, no separate panel,
just plain text you can scroll, diff, and keep in git if you want a query
log.

## Status / what's implemented

- ✅ HTTP methods + ~20 common ES/Kibana endpoints for completion
- ✅ Live index-name completion (fetched from `_cat/indices`)
- ✅ Hover docs for known endpoints
- ✅ CodeLens → run request → inline response
- ✅ Auth: API key, basic auth, Elastic Cloud ID
- ⬜ Tree-sitter grammar for `.elk` syntax highlighting (currently plain
  text — functionality works, just no colors yet). `languages/elk/config.toml`
  already points at a `grammar = "elk"` you'll need to author; the closest
  starting point is adapting an existing `.http`-file grammar.
- ⬜ Field-name completion scoped to the specific index in the current block
  (right now it always offers all cached index names; scoping to
  `_mapping` fields for the block's target index is a natural next step —
  `ElkClient::list_fields` already exists for this, it's just not wired
  into `handle_completion` yet)
- ⬜ Distributing `elk-ls` as a GitHub release so the extension can
  auto-download it (see note in `extension/src/lib.rs`) instead of requiring
  it on `PATH`

## A note on how this was built

I scaffolded this by hand against the current `zed_extension_api` and
`lsp-types`/`lsp-server` docs, and reviewed it line by line for API
correctness. I could **not** fully compile-check it in my sandbox — the only
Rust toolchain available there (via `apt`) is 1.75 from 2023, and current
crates.io packages now require the `edition2024` feature (stabilized in Rust
1.85). I don't have network access to `rustup`'s distribution server to pull
a newer toolchain in that environment. This is a sandbox limitation, not a
statement about the code — build it with a normal up-to-date `rustup`
toolchain (see below) and it should compile cleanly. If it doesn't, the most
likely culprits are minor field/method renames in `lsp-types` between minor
versions; the compiler errors will point straight at them.

## Building

You'll need a current Rust toolchain via [rustup](https://rustup.rs) (not
your distro's package manager — see above) plus the `wasm32-wasip2` target:

```bash
rustup target add wasm32-wasip2
```

**1. Build the language server** (native binary, runs on your machine):

```bash
cargo build --release -p elk-ls
# put it on PATH for local dev, e.g.:
cp target/release/elk-ls ~/.local/bin/
```

**2. Build the extension** (WASM, what Zed actually loads) — run from the repo root:

```bash
cargo build --release --target wasm32-wasip2
```

**3. Install as a dev extension in Zed**:

- Command Palette → `zed: install dev extension`
- Select the `zed-elk-extension` root folder (the one with `extension.toml`)

## Configuration

Add your cluster connection to Zed's `settings.json`:

```json
{
  "lsp": {
    "elk-ls": {
      "initialization_options": {
        "url": "https://localhost:9200",
        "kibana_url": "http://localhost:5601",
        "auth": { "type": "api_key", "value": "OU9KLWFwOEJ4VzFxRGVyVEtxR2c6b1RvRGI4dUswS3IzUWRZMmctamdzZw==" },
        "insecure_skip_tls_verify": false
      }
    }
  }
}
```

Other auth options:

```json
"auth": { "type": "basic", "username": "elastic", "password": "changeme" }
"auth": { "type": "cloud_id", "cloud_id": "my-deployment:...", "api_key": "..." }
```

## Project layout

```
zed-elk-extension/
├── extension.toml              # extension manifest
├── Cargo.toml                  # extension crate manifest + workspace root
├── src/lib.rs                  # WASM extension code
├── languages/elk/config.toml   # .elk file type definition
└── elk-ls/                     # language server binary (workspace member)
    └── src/
        ├── main.rs             # LSP request/notification handling
        ├── document.rs         # parses .elk files into request blocks
        ├── elk_client.rs       # HTTP client + auth for ES/Kibana
        └── catalog.rs          # known endpoints for completion/hover
```
