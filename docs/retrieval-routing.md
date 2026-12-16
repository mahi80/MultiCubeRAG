# Configurable multi-endpoint retrieval routing

## Responsibility boundary

MultiCubeRAG orchestrates existing retrieval services. It does not replace or reimplement their internal retrieval pipeline.

Each configured endpoint owns its existing Azure AI Search index selection and querying, BM25 + vector/hybrid retrieval, Azure RRF and/or semantic ranking, Cohere reranking where configured, endpoint-specific filtering and chunk assembly.

MultiCubeRAG sends a request to each selected endpoint and consumes its returned chunks. It must not independently call Azure AI Search or Cohere for these sources.

## Runtime flow

1. Resolve primary product and release from explicit request fields and query understanding.
2. Load that product's routing profile from the registry.
3. Select its primary endpoint plus configured additional endpoints. Additional sources may be unconditional or conditional on query intent, terms, language, release or metadata.
4. Build a separate request payload for each endpoint using its configured field and filter mappings.
5. Fan out concurrently with bounded concurrency and per-endpoint timeout/retry policy.
6. Normalize each response into a common chunk envelope while retaining original payload and ranking metadata.
7. Merge/deduplicate across endpoints. Preserve each source's own rank/score; do not pretend scores from different rerankers are calibrated.
8. Apply optional cross-source ranking only if explicitly configured. Default is rank-based fusion, not another Cohere call.
9. Return chunks with endpoint, index, product, release, language, metadata, source URL, source rank and source scores.

## Configuration model

The registry has two layers:

- endpoints: independent deployed retrieval services, each with URL, authentication reference, request mapping, response mapping, timeout and candidate limit.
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

The sample configuration routes Designcenter to its primary Designcenter RAG endpoint, Simcenter, NX, Knowledge Base articles and SXA training URL endpoint.

These are examples/placeholders. Replace them with real endpoint URLs, authentication configuration, request mappings and response paths. Additional sources are configuration, not Rust conditionals.

A Teamcenter request can select the appropriate release-specific Teamcenter endpoint and configured patch/custom-content endpoints. A release-specific profile must not silently fall back to another release unless explicitly allowed by policy.

## Security

- Resolve endpoint credentials from environment variables or a secret manager; never store secrets in YAML.
- Apply tenant, user, role, classification, customer and product ACL constraints to every endpoint request.
- Endpoint-specific static filters are additive and may narrow access; they must never remove mandatory security filters.
- Do not forward caller-supplied raw OData or query-language expressions unless the endpoint explicitly supports a validated filter contract.
- Record selected endpoints and routing reasons without logging secrets or sensitive chunk contents.

## Failure and observability

A failed optional additional endpoint should produce a warning while successful endpoint results are returned. A failed required primary endpoint should be visible as a retrieval failure. Record per endpoint: latency, status, timeout/retry count, returned chunk count, response schema errors and source identity.

## Response normalization

Retain at least endpoint ID, source index/collection, chunk/document ID, text, title, URL, breadcrumb, product, release/version, language, metadata and access labels, source rank, retrieval score, reranker score and reranker name. Preserve raw source result where permitted by retention policy.

Do not compare raw scores across different endpoints as if they shared a common scale. Prefer reciprocal-rank fusion across endpoint result lists when cross-source ordering is required.
