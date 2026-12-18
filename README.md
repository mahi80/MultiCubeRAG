# MultiCubeRAG

**A Rust-first multi-cube retrieval and reasoning engine that combines independent RAG endpoints with governed knowledge graphs.**

## Current API foundation

The `multicube-api` crate now provides:
- `GET /health` — process liveness.
- `GET /ready` — loaded catalog status.
- `POST /api/plan` — configuration-driven product/release source planning.
- `POST /api/query` — currently returns an explicit `planned_only` execution state. It does not claim to have queried sources.

Retrieval fan-out and provider adapters are the next implementation milestone. Until they are implemented, `/api/query` must not be interpreted as a completed RAG answer.

## Run locally

From the repository root:

```bash
cargo run -p multicube-api
```

The server defaults to `127.0.0.1:8081` and loads `config/client.example.yaml`, re-reading it every `MULTICUBERAG_CONFIG_RELOAD_SECONDS` (default 300). The example uses placeholder index names and holds no URLs or credentials. See [client config](docs/CLIENT-CONFIG.md).

PowerShell:

```powershell
$env:MULTICUBERAG_BIND = "127.0.0.1:8081"
$env:MULTICUBERAG_CLIENT_CONFIG = "config/client.example.yaml"
cargo run -p multicube-api
```

## Query example

```bash
curl -X POST http://127.0.0.1:8081/api/plan \
  -H "content-type: application/json" \
  -d '{"query":"procurement in BOM","product":"Designcenter","release":"2612","top_k":10,
       "filters":[{"field":"book_title","exclude":["Old Guide"],"index":"kb"}]}'
```

## Test

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --all-targets
```

See [client config](docs/CLIENT-CONFIG.md) and [example](config/client.example.yaml), [shared Azure AI Search service topology](docs/SHARED-SEARCH-SERVICE.md), and [provider execution/security contract](docs/PROVIDER-EXECUTION.md), and the architecture/implementation documentation for source ownership and retrieval contracts.
