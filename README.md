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

The server defaults to `127.0.0.1:8081` and loads `config/catalog.example.yaml`. The example catalog is intentionally disabled-by-default and contains no real endpoint URLs or credentials.

PowerShell:

```powershell
$env:MULTICUBERAG_BIND = "127.0.0.1:8081"
$env:MULTICUBERAG_CATALOG_PATH = "config/catalog.example.yaml"
cargo run -p multicube-api
```

## Query example

```bash
curl -X POST http://127.0.0.1:8081/api/plan \
  -H "content-type: application/json" \
  -d '{"query":"NX modeling workflow","product":"NX","release":"2612","top_k":8}'
```

## Test

```bash
cargo fmt --all -- --check
cargo test --workspace --all-targets
```

See [Siemens PLM catalog example](config/catalog.example.yaml), [shared Azure AI Search service topology](docs/SHARED-SEARCH-SERVICE.md), and [provider execution/security contract](docs/PROVIDER-EXECUTION.md), and the architecture/implementation documentation for source ownership and retrieval contracts.
