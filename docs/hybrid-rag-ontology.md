# Hybrid RAG and ontology architecture

## Why combine RAG with an ontology?

MultiCubeRAG should use retrieval-augmented generation and governed ontology/knowledge-graph retrieval as complementary evidence mechanisms, not competing architectures.

- **RAG retrieves unstructured evidence:** manuals, engineering bulletins, SOPs, troubleshooting guides, training material and release documentation.
- **Ontology and graph retrieval provide structured meaning:** typed entities, explicit relationships, constraints, revision/effectivity context and approved facts.
- **MultiCubeRAG orchestrates both:** it plans which endpoints and graph operations are relevant, executes them, and assembles a traceable evidence package.

A vector similarity score is not proof that two engineering objects are related. Conversely, a graph may establish that two objects are connected but may not contain the latest procedure or explanatory documentation. Combining both closes these gaps.

## Responsibility boundaries

| Component | Responsibility |
|---|---|
| Existing RAG endpoints | Azure AI Search BM25/vector/hybrid retrieval, Azure ranking and endpoint-local Cohere reranking where configured; return chunks with source metadata |
| GraphBuilder | Source ingestion, ontology lifecycle, entity/relation extraction, entity resolution, evidence verification, SME approval, temporal facts, graph persistence and audit |
| MultiCubeRAG | Query understanding, cube planning, endpoint fan-out, graph retrieval orchestration, evidence normalization/fusion, coverage and context assembly |
| Calling LLM/assistant | Explain the evidence and answer the user; it must not invent missing graph edges or source facts |

MultiCubeRAG must consume GraphBuilder through its supported API or read-only MCP surface. It must not create a second ontology pipeline or write directly to GraphBuilder's graph store.

## Hybrid query flow

```mermaid
flowchart TD
    A[User question + identity + product/version] --> B[MultiCubeRAG query understanding]
    B --> C[Planner and cube registry]
    C --> D1[Existing RAG endpoints]
    C --> D2[GraphBuilder retrieval API / read-only MCP]
    C --> D3[Optional read-only PLM adapters]
    D1 --> E1[Endpoint Azure Search + ranking + Cohere]
    E1 --> F1[Ranked document chunks]
    D2 --> F2[Approved graph facts + paths + provenance]
    D3 --> F3[Authoritative object metadata / relationships]
    F1 --> G[Evidence normalization]
    F2 --> G
    F3 --> G
    G --> H[Identity, permission, revision and provenance checks]
    H --> I[Deduplication + rank fusion + graph-path preservation]
    I --> J[Coverage, conflict and freshness assessment]
    J --> K[Bounded evidence context with citations]
    K --> L[Calling LLM / assistant]
    L --> M[Grounded answer + uncertainty / evidence gaps]
```

The planner can execute independent document and graph retrieval hops concurrently. Dependent graph hops execute in order when one hop discovers identifiers needed by the next.

## Example: connector change impact

**Question:** "If connector C-100 changes, which harnesses and NX assemblies may be affected, and which validation procedure applies to release 2612?"

### Graph path

An approved graph may return a path such as:

```text
Connector C-100
  --installed_in--> Harness H-20
  --used_by-------> Assembly A-10
```

The graph evidence must include the actual fact/edge IDs, relation types, source references, approval state, applicable product/revision/effectivity and freshness metadata when available. The path above is illustrative; it is not a claim about live Siemens data.

### RAG evidence

In parallel, MultiCubeRAG routes to configured endpoints to retrieve:
- the connector change bulletin and release-specific documentation;
- harness and assembly technical documents;
- the approved validation procedure applicable to release 2612;
- relevant troubleshooting or training material.

Each endpoint continues to run its existing retrieval and optional Cohere reranking pipeline. MultiCubeRAG does not run Cohere again over those results by default.

### Evidence assembly

The final evidence package should keep graph and document evidence distinguishable:

| Evidence type | Example payload | What it supports |
|---|---|---|
| Approved graph fact | Connector-to-harness edge with fact ID and provenance | Explicit engineering relationship |
| Graph path | Harness-to-assembly path with edge IDs | Dependency/impact chain |
| RAG chunk | Procedure paragraph with URL, section/page and release metadata | Validation instructions |
| RAG chunk | Change bulletin with revision/date | Change context and applicability |

The answer may state that an assembly is affected only when the relationship evidence is valid for the requested configuration and access scope. If the graph has no approved relationship, RAG co-mentions must not be promoted into a confirmed graph edge. Report the uncertainty or evidence gap instead.

## Common evidence contract

Both adapters should produce a common envelope while preserving their different semantics. Suggested fields:

- `evidence_id`, `evidence_type` (`document_chunk`, `approved_fact`, `graph_path`, `source_record`);
- `source_system`, `source_id`, `endpoint_or_graph_id`;
- `document_id`, `chunk_id`, or `fact_id` / `edge_id` as applicable;
- original `text` or structured `subject`, `predicate`, `object`;
- `path` with ordered nodes and edges for graph paths;
- `product`, `version`, `revision`, `effectivity`, `valid_from`, `valid_to` when supplied;
- `url`, `title`, `breadcrumb`, page/section and language for document evidence;
- `approval_status`, approver and approval timestamp for governed facts when exposed;
- source-local rank and native scores for RAG; graph traversal depth/path metadata for graph evidence;
- tenant, classification, ACL and authorization provenance;
- retrieval timestamp, source freshness/sync timestamp and request correlation ID.

Do not fabricate missing values. Preserve original chunk text and graph fact identity. A generated explanation or summary is a derived field, never a replacement for the original evidence.

## Fusion rules: do not flatten trust into one score

RAG ranks and graph facts have different meanings. Do not compare a Cohere score with graph confidence, approval status or traversal depth as if they shared a calibrated scale.

Recommended policy:

1. Enforce authorization and product/revision/effectivity constraints before evidence can enter the final context.
2. Preserve approved graph facts and their complete paths as structured evidence.
3. Use endpoint-local ranks and rank-based RRF to merge independent RAG result lists; do not compare raw scores across endpoints.
4. Apply configurable evidence-type priorities and query-specific coverage requirements. For impact questions, required graph relationships must be present; for procedure questions, relevant document evidence must be present.
5. Detect conflicting revisions, facts and document statements. Surface conflicts rather than silently selecting one.
6. Keep separate provenance and trust labels for approved graph facts, source records, and unstructured document statements.
7. Return coverage gaps when a selected source fails, a graph path is incomplete, or no approved fact exists.

The final context is therefore a **typed evidence bundle**, not merely a flat list of chunks.

## Security and correctness

- Carry authenticated principal, tenant, roles, customer, product, version, configuration and classification constraints into every retrieval hop.
- Treat LLM-extracted entity IDs and filters as untrusted proposals; validate them against source contracts and policy.
- Re-check access for every graph node, edge and backing source document.
- Do not cross revision or effectivity boundaries unless the query explicitly requests historical or cross-version analysis.
- Distinguish approved facts from proposed, rejected or unverified extractions.
- Never infer a missing relationship from vector similarity or co-occurrence alone.
- State when results are not exhaustive because an endpoint, graph source or traversal budget was unavailable or limited.
- Keep the initial integration read-only; no PLM mutations or engineering workflow actions.

## Implementation sequence

1. Finalize the GraphBuilder retrieval contract for approved facts, paths, provenance, status and revision filters.
2. Implement/verify the Python GraphBuilder adapter against that contract.
3. Define typed graph evidence and document evidence variants in the shared domain model.
4. Extend the planner to produce mixed plans containing RAG endpoint hops and graph query hops.
5. Implement authorization, revision/effectivity and provenance validation for both evidence types.
6. Keep RAG endpoint-local Cohere behavior unchanged; use rank-based RRF only across independent RAG endpoint lists.
7. Add graph-aware coverage and conflict reporting to context assembly.
8. Build integration tests for impact analysis and procedure lookup using sanitized, versioned fixtures.
9. Evaluate separately: graph path correctness, retrieval recall, citation correctness, revision correctness, evidence coverage and unsupported-claim rate.

## Non-goals

- Rebuilding GraphBuilder's ontology or approval lifecycle in MultiCubeRAG.
- Treating vector similarity as a relationship assertion.
- Flattening graph facts and RAG chunks into one untyped score list.
- Using an LLM to silently repair missing or contradictory engineering evidence.
- Claiming live graph or PLM integrations before endpoint contracts and integration tests exist.
