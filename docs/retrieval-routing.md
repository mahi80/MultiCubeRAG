# Configurable multi-endpoint retrieval routing

> **Superseded (Dec 2026):** this describes the earlier design where independent RAG endpoints owned retrieval and reranking. CubeRAG now queries Azure AI Search indexes directly and Cohere does the final rerank. See the [README](../README.md) and [client config](CLIENT-CONFIG.md).


## Responsibility boundary

MultiCubeRAG orchestrates existing retrieval services. It does not replace or reimplement their internal retrieval pipeline.

Each endpoint owns its existing Azure AI Search index selection and querying, BM25 + vector/hybrid retrieval, Azure RRF and/or semantic ranking, Cohere reranking where configured, endpoint-specific filtering and chunk assembly. MultiCubeRAG consumes the chunks returned by those endpoints. It does not call Azure AI Search or Cohere directly for these sources and does not run a second Cohere pass after fan-out.

## Runtime flow

1. Resolve primary product and release from explicit request fields and query understanding.
2. Load that product's routing profile from the registry.
3. Select its primary endpoint plus configured additional endpoints. Additional sources may be unconditional or conditional on query intent, terms, language, release or metadata.
4. Build a separate request payload for each endpoint using its configured field and filter mappings.
5. Fan out concurrently with bounded concurrency and per-endpoint timeout/retry policy.
6. Normalize every returned chunk. Preserve the full original text and endpoint-native metadata; do not trim the candidate pool during normalization.
7. Deduplicate only when stable source identity proves that two results refer to the same underlying chunk. Keep every endpoint/source reference for a merged chunk.
8. Fuse endpoint result lists using reciprocal-rank fusion (RRF), based on one-based rank positions. Preserve native scores but never compare raw scores from different endpoints as if calibrated.
9. Run source-aware context selection over the fused candidates. Give eligible sources a coverage opportunity before filling remaining slots by fused rank. This is a selection policy, not another reranker.
10. Return the selected chunks with complete provenance, coverage information and selection diagnostics.

## Candidate pool and final context are different limits

The endpoint candidate limit controls how many already-reranked chunks are collected from each endpoint. The final Top-K controls how many chunks are placed in the answer context. They must not be conflated.

For the initial Designcenter vertical slice, request up to 20 candidates from each selected endpoint (Designcenter, Simcenter, NX, Polarion, Knowledge Base and SXA training). With six successful endpoints, the orchestrator can therefore receive up to 120 candidates before deduplication and final selection. Keep these candidates available through fusion and selection; do not truncate to the final Top-K immediately after merging.

## Source-aware selection

The selector operates on endpoints selected by the routing plan and which returned valid results. It is not a rigid quota system:

- A source is eligible only if it was selected for this query, completed successfully and returned valid normalized chunks.
- If configured, an endpoint-specific native quality threshold may exclude weak results. Such thresholds are interpreted only within that endpoint's own score scale.
- When the final context has enough slots, make a first-pass coverage selection of the best eligible candidate from each source, ordered by configured source priority and then source-local rank.
- If eligible sources outnumber available slots, use configured source priority and source-local rank to decide which sources receive the limited slots; report the coverage shortfall.
- Fill all remaining slots by global RRF order, while respecting any configured per-source maximum.
- If a source is not selected by the plan, returns no valid results, or fails its endpoint-local quality gate, it receives no slot.
- Never invent a chunk to satisfy coverage. Report sources that were selected but returned no usable evidence.

The default first-pass coverage is one chunk per eligible source, not a fixed minimum number of chunks per source. Additional slots are earned through the fused ranking. Endpoint-specific quality gates are optional and must not compare one endpoint's Cohere score with another endpoint's score.

RRF produces a common rank-fusion score from rank positions; it does not establish semantic relevance across sources. Source eligibility comes from query routing and optional endpoint-local quality checks. If stronger cross-source semantic calibration is required later, it needs an explicitly evaluated design; it must not be approximated by comparing native scores.

## Configuration model

The registry has two layers:

- endpoints: independent deployed retrieval services, each with URL, authentication reference, request mapping, response mapping, timeout, candidate limit and optional local quality gate.
- products: product profiles that select a primary endpoint and zero or more additional endpoint IDs, optionally conditional.

An endpoint can be reused by multiple product profiles. Product profiles do not hardcode endpoint URLs.

## Normalized request

    {
      "query": "How does the Designcenter workflow work?",
      "product": "Designcenter",
      "version": "2612",
      "top_k": 8,
      "language": "en",
      "filters": {
        "customer": "acme",
        "content_type": ["documentation", "training"]
      },
      "include_additional_sources": true
    }

Each endpoint mapping decides how these fields are represented. One endpoint may accept query, another question; one may call the release version, another product_version. The router must not assume all RAG services share one payload schema.

## Example: Designcenter

The sample configuration routes Designcenter to its primary Designcenter RAG endpoint, Simcenter, NX, Polarion, Knowledge Base articles and SXA training URL endpoint.

These are examples/placeholders. Replace them with real endpoint URLs, authentication configuration, request mappings and response paths. Additional sources are configuration, not Rust conditionals.

A Teamcenter request can select the appropriate release-specific Teamcenter endpoint and configured patch/custom-content endpoints. A release-specific profile must not silently fall back to another release unless explicitly allowed by policy.

## Security

- Resolve endpoint credentials from environment variables or a secret manager; never store secrets in YAML.
- Apply tenant, user, role, classification, customer and product ACL constraints to every endpoint request.
- Endpoint-specific static filters are additive and may narrow access; they must never remove mandatory security filters.
- Do not forward caller-supplied raw OData or query-language expressions unless the endpoint explicitly supports a validated filter contract.
- Record selected endpoints and routing reasons without logging secrets or sensitive chunk contents.

## Failure and observability

A failed optional additional endpoint should produce a warning while successful endpoint results are returned. A failed required primary endpoint should be visible as a retrieval failure. Record per endpoint: latency, status, timeout/retry count, returned chunk count, response schema errors, native rank metadata, deduplication count and source identity.

Return a coverage report with selected endpoints, successful endpoints, endpoints with no usable results, endpoint failures, eligible sources, represented sources and any source-coverage shortfall.

## Response normalization

Retain at least endpoint ID, source index/collection, chunk/document ID, full text, title, URL, breadcrumb, product, release/version, language, metadata and access labels, source rank, retrieval score, reranker score and reranker name. Preserve raw source result where permitted by retention policy. Keep the original chunk payload separate from any optional excerpt prepared for downstream context budgeting.

See [endpoint payload contract](endpoint-payload-contract.md) and [evidence fusion and context selection](evidence-fusion-and-context-selection.md).
