# MultiCubeRAG (CubeRAG)

Python retrieval orchestration over Azure AI Search for the Siemens engineering assistant.
One request (product, release, filters) is routed to the product's index plus any client-configured
additional indexes, searched in parallel (BM25 + vector hybrid), enriched with chunks found through
the ontology (GraphBuilder over Cosmos Gremlin), merged, and reranked by Cohere.

```
request ──► plan (client config)
        ├─► embed once (Azure OpenAI) ──► search selected indexes in parallel (top 20 each, OData filters)
        └─► GraphBuilder graph-only (approved facts → chunk ids) ──► fetch those ids from the same
            indexes under the same filters
        ──► dedupe + rank-based RRF cap (pool ≤ 150; found by both = ranked higher)
        ──► Cohere rerank ──► top_k chunks + supporting facts + per-index / graph status
```

| Piece | Where |
|---|---|
| Client config: indexes, routing rules, include/exclude filters | [`config/client.example.yaml`](config/client.example.yaml), [docs](docs/CLIENT-CONFIG.md) |
| Routing + OData filters | `src/cuberag/planner.py` |
| Azure Search / Azure OpenAI / Cohere clients | `src/cuberag/clients.py` (Entra ID via `az login`/managed identity, or API key) |
| Orchestration | `src/cuberag/service.py` |
| API | `src/cuberag/api.py` |
| Ontology path | `CubeRAG._graph` in `service.py`; contract test against a real GraphBuilder response in `tests/fixtures/` |

The ontology itself is built by GraphBuilder from the index metadata and chunk text
(`rag-sources.yaml`, synced into Cosmos Gremlin). CubeRAG needs GraphBuilder's
`POST /api/workspaces/{ws}/graph/retrieve` (branch `feat/multicuberag-graph-retrieval`).

## Behaviour

- Product and release come from the payload; query text never selects a product. Matching is exact.
- Products without a routing rule search only their own index.
- One failing or slow index never sinks the query: each index reports `completed`, `failed`, `timed_out` or `unauthorized`, and a warning marks results as incomplete.
- No embedding deployment configured → keyword (BM25) only, with a warning.
- Cohere not configured or failing → results ordered by per-index rank, with `rerank` set to `not_configured` / `failed`. Nothing is silently presented as reranked.
- Native Azure scores are never compared across indexes.
- Graph results obey routing and filters: a graph chunk from an index this request doesn't search, or one the plan's filter rejects (excluded book, other release), is dropped and counted. Facts are returned only if they back a returned chunk.
- GraphBuilder down or slow → index results still return; `graph.status` is `failed` / `partial` with a warning.

## Run locally

```bash
python -m venv .venv && source .venv/bin/activate   # Windows: .venv\Scripts\activate
pip install -e ".[dev]"
az login                                             # Entra ID for Azure Search / OpenAI
export AZURE_SEARCH_ENDPOINT=https://<service>.search.windows.net
export AZURE_OPENAI_ENDPOINT=https://<aoai>.openai.azure.com
export AZURE_OPENAI_EMBEDDING_DEPLOYMENT=<embedding-deployment>   # placeholder until confirmed
export COHERE_ENDPOINT=<cohere-endpoint> COHERE_API_KEY=<key>
export CUBERAG_CLIENT_CONFIG=config/client.example.yaml
uvicorn cuberag.api:app_factory --factory --port 8081
```

All settings: [`.env.example`](.env.example). Values written as `<placeholder>` count as unset.

```bash
curl -X POST http://127.0.0.1:8081/api/query -H "content-type: application/json" -d '{
  "query": "procurement in BOM", "product": "Designcenter", "release": "2612", "top_k": 10,
  "filters": [{"field": "book_title", "exclude": ["Old Guide"], "index": "kb"}]
}'
```

`POST /api/plan` returns the routing plan and per-index `$filter` without searching. `GET /ready` returns 503 until Azure Search is configured.

## Test

```bash
ruff check . && ruff format --check . && pytest -q
```

Tests mock Azure and Cohere; no credentials needed.
