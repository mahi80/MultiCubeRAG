# Implementation plan

This plan separates the repository bootstrap from actual implementation. A folder in the target tree is not considered complete until it has code, tests and documented contracts.

## Stage 0 — Architecture baseline
- [x] Inspect GraphBuilder's current documented capabilities.
- [x] Establish repository boundary (moved from Rust to Python, Dec 2026).
- [x] Define target workspace and Siemens logical cubes.
- [x] Document GraphBuilder and Azure AI Search integration boundaries.
- [ ] Add Cargo workspace and CI baseline.
- [x] Define independent RAG endpoint registry, per-product fan-out profiles and endpoint-specific payload/response mappings.
- [x] Specify candidate-pool preservation, cross-endpoint RRF, provenance-preserving deduplication and source-aware context selection.
- [x] Specify candidate-pool preservation, cross-endpoint RRF, provenance-preserving deduplication and source-aware context selection.

## Stage 1 — Domain contracts and cube registry
- [ ] Create typed IDs, QueryRequest, SecurityContext, CubeDefinition, RetrievalHop, EvidenceItem, Provenance and QueryResult.
- [ ] Define versioned YAML cube configuration and schema validation.
- [ ] Add Siemens example cube definitions without secrets or assumed live endpoints.
- [ ] Add unit tests for invalid relations, missing adapters and policy defaults.

Exit criteria: configuration loads deterministically; invalid or unsafe cube definitions fail closed.

## Stage 2 — Independent RAG endpoint adapters
- [ ] Define an async RAG endpoint adapter contract.
- [ ] Load endpoint definitions and product/release routing profiles from YAML.
- [ ] Support independent endpoint URLs, authentication references, timeouts and retry policies.
- [ ] Build endpoint-specific request payloads from normalized query/product/version/top_k/language/metadata fields.
- [ ] Normalize endpoint-specific response shapes into a common chunk envelope, preserving the full original chunk text and native ranking metadata.
- [ ] Fan out to selected endpoints concurrently with required/optional source semantics.
- [ ] Preserve each endpoint's index, chunk IDs, source URL, product/release, language, metadata, source-local rank, retrieval score and Cohere rerank metadata.
- [ ] Retain the full candidate pool until cross-source fusion and final context selection are complete.
- [x] Add bounded cross-endpoint deduplication that merges only proven identical chunks and retains every provenance reference.
- [x] Implement cross-endpoint RRF using one-based endpoint-local ranks; never compare raw scores from independent endpoints.
- [x] Implement source-aware context selection: one first-pass candidate per eligible source when slots permit, then fill remaining slots by fused rank; no rigid per-source quotas.
- [ ] Add endpoint-local quality gates as optional configuration, never as cross-endpoint score comparisons.
- [x] Remove the MultiCubeRAG Cohere reranker module; endpoint-owned reranking remains upstream.
- [ ] Add contract and algorithm tests for candidate preservation, deduplication/provenance, RRF, source coverage, source failures and final token budget.

Exit criteria: one product query fans out to its configured independent RAG services, retains every returned candidate through consolidation and returns a provenance-complete context set. Each RAG service retains ownership of its existing Azure BM25/vector/RRF/semantic/Cohere pipeline. MultiCubeRAG does not call Azure Search or Cohere directly for these sources. The fusion and source-aware selection functions are implemented; endpoint fan-out and API integration remain outstanding.

## Stage 3 — Query understanding and planning
- [ ] Define provider-neutral LLM interface and Azure OpenAI implementation.
- [ ] Produce schema-validated query intent and entity candidates.
- [ ] Implement deterministic capability-based cube selection.
- [ ] Build bounded multi-hop plans with dependencies and expected evidence.
- [ ] Validate plan against security context, cube capabilities and execution budgets.
- [ ] Add explain-plan output and tests for ambiguous or under-specified requests.

Exit criteria: representative questions produce explainable plans; the model cannot widen permissions or invent available source capabilities.

## Stage 4 — Execution and evidence fusion
- [ ] Execute independent hops concurrently and dependent hops sequentially.
- [ ] Add timeout, cancellation, retry, backoff, circuit breaker and result caps.
- [ ] Normalize evidence and deduplicate while retaining all source references.
- [ ] Detect contradictory revisions, invalid paths and incomplete evidence chains.
- [ ] Add coverage verdicts and explicit unsupported-hop reporting.
- [ ] Add context assembly with citation map.

Exit criteria: a multi-hop query returns a complete trace and refuses to state unsupported relationships as facts.

## Stage 5 — Siemens PLM domain adapters
- [ ] Agree authoritative API/data contracts with Teamcenter, NX and Capital owners.
- [ ] Implement read-only adapters behind feature flags.
- [ ] Resolve stable cross-system identifiers and mapping rules.
- [ ] Add revision, effectivity, configuration and lifecycle semantics.
- [ ] Test change-impact and BOM-to-CAD-to-electrical traceability scenarios.

Exit criteria: every cross-product relationship is backed by an authoritative source record or approved GraphBuilder fact.

## Stage 6 — API, security and operations
- [ ] Expose query, explain-plan, health and readiness endpoints.
- [ ] Integrate Entra ID/OIDC or the deployment's approved identity boundary.
- [ ] Propagate principal/group/tenant scope to every adapter.
- [ ] Add structured tracing, metrics, audit-safe logs and secret management.
- [ ] Add container build and Azure deployment templates.
- [ ] Run security tests for cross-tenant and cross-revision leakage.

Exit criteria: deployment is observable, least-privilege and fail-closed.

## Stage 7 — Evaluation and rollout
- [ ] Build a Siemens question set with SME-approved expected evidence.
- [ ] Compare current Azure AI Search RAG against Azure AI Search + GraphBuilder + MultiCubeRAG.
- [ ] Measure recall@k, MRR/nDCG, answer correctness, citation precision, evidence coverage, latency and cost.
- [ ] Run ablations: search-only, graph-only, search+graph, multi-hop planner.
- [ ] Set release gates and regression thresholds.
- [ ] Pilot one product pair before enabling NX + Teamcenter + Capital together.

Exit criteria: demonstrated improvement on agreed datasets without unacceptable latency, cost or security regression.

## Suggested first vertical slice

Start with a Designcenter query and configure six independent endpoints: Designcenter primary, Simcenter, NX, Polarion, Knowledge Base articles and SXA training URLs.
1. Resolve Designcenter as the primary product.
2. Load its configured additional endpoint list.
3. Send each endpoint its own mapped payload and request up to 20 already-reranked candidates.
4. Let each endpoint run its existing retrieval, Azure RRF/semantic and Cohere reranking pipeline.
5. Retain the complete merged candidate pool; do not truncate to the final context Top-K.
6. Normalize, deduplicate by stable identity and preserve all source references.
7. Apply rank-based RRF followed by source-aware selection. Give each eligible source a first-pass opportunity when slots permit, then fill remaining slots by fused rank.
8. Return the final context and an explain-plan/coverage report showing selected, successful, empty and failed endpoints, plus represented sources.

Then add Teamcenter release profiles (2612, 2606, 2512, etc.) and matching patch/custom-content endpoints through configuration.

## Explicitly out of scope for the first release

- Automatic PLM change execution or release.
- Unreviewed LLM-proposed graph facts as trusted evidence.
- Re-embedding or copying every existing Azure AI Search index.
- A new graph database owned by MultiCubeRAG.
- Model training or GPU dependency.
- A second Cohere reranking pass over the pooled endpoint results.
