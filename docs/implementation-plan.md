# Implementation plan

This plan separates the repository bootstrap from actual implementation. A folder in the target tree is not considered complete until it has code, tests and documented contracts.

## Stage 0 — Architecture baseline
- [x] Inspect GraphBuilder's current documented capabilities.
- [x] Establish repository boundary and Rust-first direction.
- [x] Define target workspace and Siemens logical cubes.
- [x] Document GraphBuilder and Azure AI Search integration boundaries.
- [ ] Add Cargo workspace and CI baseline.

## Stage 1 — Domain contracts and cube registry
- [ ] Create typed IDs, QueryRequest, SecurityContext, CubeDefinition, RetrievalHop, EvidenceItem, Provenance and QueryResult.
- [ ] Define versioned YAML cube configuration and schema validation.
- [ ] Add Siemens example cube definitions without secrets or assumed live endpoints.
- [ ] Add unit tests for invalid relations, missing adapters and policy defaults.

Exit criteria: configuration loads deterministically; invalid or unsafe cube definitions fail closed.

## Stage 2 — Adapter contracts and first read-only integrations
- [ ] Define async Retriever and GraphEvidenceProvider traits.
- [ ] Implement Azure AI Search REST adapter for existing indexes/aliases.
- [ ] Support hybrid retrieval, filters, paging, timeout and bounded retry.
- [ ] Implement GraphBuilder adapter against its documented API or read-only MCP contract.
- [ ] Preserve source chunk IDs, fact IDs, quote, URL, revision and provenance.
- [ ] Add adapter contract tests and authorization-filter tests.

Exit criteria: a single-cube query can retrieve Azure chunks and approved GraphBuilder facts without copying source vectors or writing to GraphBuilder.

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

Start with one question that requires two evidence sources:
1. Search an existing Azure AI Search product index for a documented item/change.
2. Retrieve the matching approved GraphBuilder fact and its source path.
3. Return a cited answer with a trace showing both sources.

Only after that contract is stable should the planner add multi-hop routing across NX, Teamcenter and Capital.

## Explicitly out of scope for the first release

- Automatic PLM change execution or release.
- Unreviewed LLM-proposed graph facts as trusted evidence.
- Re-embedding or copying every existing Azure AI Search index.
- A new graph database owned by MultiCubeRAG.
- Model training or GPU dependency.
