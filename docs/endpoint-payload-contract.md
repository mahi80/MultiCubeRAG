# Endpoint payload and response contracts

> **Superseded (Dec 2026):** this describes the earlier design where independent RAG endpoints owned retrieval and reranking. CubeRAG now queries Azure AI Search indexes directly and Cohere does the final rerank. See the [README](../README.md) and [client config](CLIENT-CONFIG.md).


MultiCubeRAG accepts one normalized public query and translates it into a distinct JSON request for every selected RAG endpoint.

## Normalized input

| Field | Meaning |
|---|---|
| query | User's natural-language question |
| product | Primary product/domain |
| version | Release/version requested; never silently substitute |
| top_k | Final requested number of chunks in the assembled context |
| language | Requested language/locale |
| filters | Structured metadata constraints |
| include_additional_sources | Whether configured secondary endpoints participate |

The endpoint candidate limit is separate from public `top_k`. For example, a final `top_k: 8` can fan out to six endpoints with `candidates_per_endpoint: 20`, producing up to 120 candidates for fusion and selection.

## Per-endpoint payload mapping

Mappings are configuration, not Rust code. A configured endpoint can map normalized fields to different JSON property names, fixed values or nested objects. It can omit fields it does not support. Its own retrieval service remains responsible for validating and enforcing its search filters.

The endpoint registry should support HTTP method and path, authentication mode and secret environment-variable reference, request JSON field mapping, fixed endpoint-specific fields, structured metadata filter mapping, response result-array path, response field mappings for chunk ID/text/title/URL/breadcrumb/product/release/language/metadata/rank/scores, required/optional source status, timeout, retry and candidate limit.

Mappings must be validated. Do not use eval or execute arbitrary expressions from YAML.

## Normalized chunk envelope

Every returned chunk must preserve:

- Full original text exactly as returned by the endpoint.
- Stable source ID, document ID and chunk ID when supplied; cross-endpoint deduplication requires the complete identity tuple.
- Endpoint ID and source index/collection.
- Product and release/version.
- Title, URL, breadcrumb and language.
- Structured metadata and access/classification labels.
- One-based source-local rank.
- Native retrieval score and Cohere rerank score/name, if supplied.
- Request/correlation ID and retrieval timestamp.

Keep the endpoint-native payload or a policy-approved subset for audit/debugging. Any downstream excerpt used to fit a token budget is a separate derived field with its own offsets/length; it must never overwrite the original text.

## Results, deduplication and fusion

Each endpoint returns already-retrieved and, where configured, already-Cohere-reranked chunks. MultiCubeRAG does not rerank the merged pool with Cohere.

The current Rust SearchHit contract deduplicates by stable index/collection name + chunk ID. Cross-endpoint results may be merged only when that identity proves they represent the same underlying chunk. If a future endpoint exposes a stronger source/document/chunk tuple, use the complete tuple. When chunk identity is missing, keep results separate. Preserve all endpoint/source references, source-local ranks and native scores on the merged evidence item. URL alone is not a safe chunk key; do not merge distinct chunks merely because they come from the same page.

Use RRF over source-local rank positions for cross-endpoint fusion. Preserve native scores for diagnostics and source-local quality gates, but do not compare them across endpoints. See [evidence fusion and context selection](evidence-fusion-and-context-selection.md).

## Product routing examples

- Designcenter → Designcenter primary + Simcenter + NX + Polarion + KB + SXA training.
- Teamcenter 2612 → Teamcenter 2612 primary + applicable 2612 patch/custom endpoint(s).
- Teamcenter 2606 → Teamcenter 2606 primary + applicable 2606 patch/custom endpoint(s).
- Teamcenter 2512 → Teamcenter 2512 primary + applicable 2512 patch/custom endpoint(s).

These are registry entries, not product-specific if/else branches. Add products, releases, patch collections and training sources through configuration.
