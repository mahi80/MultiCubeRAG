# Endpoint payload and response contracts

MultiCubeRAG accepts one normalized public query and translates it into a distinct JSON request for every selected RAG endpoint.

## Normalized input

| Field | Meaning |
|---|---|
| query | User's natural-language question |
| product | Primary product/domain |
| version | Release/version requested; never silently substitute |
| top_k | Final requested number of chunks |
| language | Requested language/locale |
| filters | Structured metadata constraints |
| include_additional_sources | Whether configured secondary endpoints participate |

## Per-endpoint payload mapping

Mappings are configuration, not Rust code. A configured endpoint can map normalized fields to different JSON property names, fixed values or nested objects. It can omit fields it does not support. Its own retrieval service remains responsible for validating and enforcing its search filters.

The endpoint registry should support HTTP method and path, authentication mode and secret environment-variable reference, request JSON field mapping, fixed endpoint-specific fields, structured metadata filter mapping, response result-array path, response field mappings for chunk ID/text/title/URL/breadcrumb/product/release/language/metadata/rank/scores, required/optional source status, timeout, retry and candidate limit.

Mappings must be validated. Do not use eval or execute arbitrary expressions from YAML.

## Results and fusion

Each endpoint returns already-retrieved chunks. The orchestrator preserves endpoint-native scores and reranker metadata. Cross-endpoint fusion uses rank positions by default; raw relevance scores from different RAG services are not directly comparable.

Deduplication should use stable source document/chunk identity when available. URL-based deduplication is only a fallback and must not merge distinct chunks from the same page.

## Product routing examples

- Designcenter → Designcenter primary + Simcenter + NX + KB + SXA training.
- Teamcenter 2612 → Teamcenter 2612 primary + applicable 2612 patch/custom endpoint(s).
- Teamcenter 2512 → Teamcenter 2512 primary + applicable 2512 patch/custom endpoint(s).

These are registry entries, not product-specific if/else branches. Add products, releases, patch collections and training sources through configuration.
