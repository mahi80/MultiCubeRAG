# Evidence fusion and context selection

> **Superseded (Dec 2026):** this describes the earlier design where independent RAG endpoints owned retrieval and reranking. CubeRAG now queries Azure AI Search indexes directly and Cohere does the final rerank. See the [README](../README.md) and [client config](CLIENT-CONFIG.md).


## Problem this policy addresses

A query can fan out to several independently operated RAG endpoints. Each endpoint returns its own top-ranked chunks after running its existing retrieval pipeline. If five endpoints each return 20 chunks, the orchestrator receives up to 100 candidates. Taking a single global Top-K immediately can let one endpoint dominate and remove useful evidence from NX, Polarion, Knowledge Base or SXA.

The candidate pool is not the final answer context. Keep the complete candidate pool until deduplication, fusion and source-aware selection are finished.

## Non-goals

- Do not call Azure AI Search directly for sources already exposed through RAG endpoints.
- Do not run Cohere again over the merged pool.
- Do not compare raw Cohere/retrieval scores from independent services.
- Do not rewrite or truncate the original returned chunk text during normalization or ranking.
- Do not force irrelevant sources into the answer context to satisfy a fixed quota.

## Normalized evidence item

The normalized item retains the original chunk text and all source-native information:

- stable source, document and chunk identifiers;
- full original text;
- endpoint ID and source index/collection;
- product and release/version;
- title, URL, breadcrumb, language and metadata;
- endpoint-local rank (one-based);
- native retrieval/reranker scores and reranker name, if returned;
- all source references accumulated during deduplication.

Derived excerpts for context-window budgeting are separate fields and never replace the original text.

## Rank-based fusion

For each endpoint result list, assign one-based ranks in the order returned by that endpoint. Use the endpoint-provided rank only when it is valid and unambiguous; otherwise use the response order.

For evidence item d, compute reciprocal-rank fusion:

`RRF(d) = Σ_e 1 / (k + rank(e, d))`

where the sum is over endpoint lists containing that evidence item and k is the configured RRF constant (the example configuration uses 60).

The RRF score is a rank-fusion score, not a calibrated probability of relevance. Preserve native endpoint scores for diagnostics and optional endpoint-local quality gates, but never use them to compare different endpoints.

## Deduplication and provenance

1. Use source ID (falling back to index/collection name) + document ID + chunk ID as the current implementation's deduplication identity.
2. Merge cross-endpoint results only when all three identity parts are available and prove they represent the same underlying chunk. If document or chunk identity is missing, keep the result endpoint-local.
3. Retain every endpoint/source reference, source-local rank and native score on the merged item.
4. Never deduplicate solely by URL. Multiple chunks from one page are distinct evidence.
5. If stable identity is unavailable, keep results separate; URL is never a fallback deduplication key.

A duplicate must not cause the system to lose the fact that multiple indexes or endpoints independently surfaced the same evidence.

## Source-aware selection

Selection has two passes.

### Pass 1: source coverage

An endpoint is eligible for coverage only when:
- the query planner selected it for this request;
- the endpoint completed successfully;
- it returned valid normalized chunks; and
- any optional endpoint-local quality gate passed.

When the final Top-K has enough slots, select the best candidate from each eligible endpoint once. Order this pass by configured endpoint priority, then source-local rank. If eligible endpoints outnumber available slots, use that same deterministic ordering and report the coverage shortfall.

This is a first-pass opportunity, not a quota: no source is promised multiple chunks, and no source is included if it was not selected, returned no valid evidence, failed, or failed its own configured quality gate.

### Pass 2: fill by fused rank

Fill remaining context slots from the globally RRF-sorted candidates. Apply an optional configured per-source maximum only when explicitly set. Do not discard unselected candidates from the request's evidence record; selection only determines what is sent in the final context.

### Limits and context budget

- `candidates_per_endpoint`: maximum candidate count requested from each endpoint.
- `final_top_k`: maximum number of selected chunks.
- `context_token_budget`: total context budget for selected evidence.

These are separate controls. If the context token budget is reached, skip a chunk that does not fit rather than silently modifying the stored original text. If an excerpt is explicitly created, retain its source offsets and keep the complete original chunk available for citations/audit.

## Coverage and diagnostics

Return a selection report containing:
- endpoints selected by the planner;
- endpoint success/failure/timeout state;
- candidate count per endpoint;
- valid and eligible source counts;
- represented sources in the final context;
- per-source selected counts;
- duplicate count and merged provenance references;
- final Top-K and token-budget omissions;
- source coverage shortfall, if any.

This makes it possible to distinguish a retrieval miss (the endpoint did not return the chunk) from a consolidation miss (the chunk was retrieved but not selected).

## Required tests

1. Five or six endpoints each return 20 chunks: all candidates remain available until selection.
2. One endpoint returns many high local ranks: source coverage still gives other eligible endpoints a first-pass opportunity when slots permit.
3. Fewer final slots than eligible endpoints: selection is deterministic and reports the uncovered endpoints.
4. One endpoint fails or returns no valid chunks: it receives no coverage slot; successful endpoints still contribute.
5. An endpoint-local quality gate rejects its weak candidates without comparing its score to another endpoint's scale.
6. Identical index/collection + chunk IDs from two endpoints merge into one evidence item and preserve both provenance references.
7. Different chunks from the same URL remain separate.
8. RRF uses one-based ranks and is deterministic for ties.
9. Native scores are preserved but never compared across endpoints.
10. Context token-budget overflow skips whole candidates or creates a separately tracked excerpt; original text remains unchanged.
11. No Cohere client or second reranking call is invoked by the MultiCubeRAG consolidation path.
