# Architecture

## 1. Purpose and boundary

MultiCubeRAG is the query-time coordination layer for questions whose evidence spans multiple logical knowledge domains. It coordinates search retrieval, governed graph retrieval and approved enterprise source adapters.

It deliberately does not rebuild the knowledge graph. GraphBuilder owns ontology lifecycle, source ingestion, extraction proposals, evidence verification, SME approval, entity resolution, temporal facts, graph persistence and audit. MultiCubeRAG consumes the resulting approved graph facts and retrieval contracts.

## 2. Logical components

### Retrieval endpoint registry

The registry contains independently deployed RAG endpoints and product routing profiles. A product profile selects a primary endpoint and configured additional endpoints (for example Designcenter plus Simcenter, NX, Knowledge Base and SXA training). Endpoint payload and response schemas are independently configurable. The registry also supports release-specific profiles and patch/custom-content endpoints.

Each endpoint owns its existing retrieval implementation, including Azure AI Search BM25/vector hybrid search, Azure RRF/semantic ranking and Cohere reranking where configured. MultiCubeRAG invokes the endpoint and consumes its already-retrieved chunks; it does not duplicate Azure Search or Cohere retrieval/reranking.

### Cube registry
Loads versioned cube definitions and validates that every declared source adapter exists. A cube declares domain, entity types, relation types, capabilities, source identifiers, supported operations, security requirements and freshness policy.

### Query understanding
Converts the user question into a typed request:
- intent and expected answer shape;
- entities and identifiers;
- product/domain scope;
- revision, effectivity and configuration constraints;
- requested time perspective;
- caller security context.

LLM output is a proposal. It is schema-validated and cannot override caller identity, authorization filters or policy.

### Planner
Selects candidate cubes using declared capabilities and query entities. Produces a directed plan of retrieval hops with dependencies, budgets, expected evidence and stop conditions. The plan is inspectable and validated before execution.

### Execution engine
Runs independent hops concurrently and dependent hops sequentially. Enforces hop count, wall-clock timeout, per-adapter timeout, result limits, cancellation, bounded retries and circuit-breaking. Retries are restricted to transient failures and respect Retry-After.

### Adapters
Adapters implement typed contracts and translate between MultiCubeRAG requests and source-specific APIs. Initial adapters:
- Azure AI Search: existing indexes/aliases, hybrid and vector search, metadata filters and original chunk references.
- GraphBuilder: approved fact lookup, graph neighborhood/path retrieval and provenance.
- Teamcenter, NX and Capital: read-only metadata and relationship retrieval, added only when API access and contracts are available.

### Evidence service
Normalizes evidence into one envelope while retaining original source identity. It performs deduplication, provenance checks, revision/effectivity checks, contradiction detection, authorization-scope checks and coverage assessment. It must never convert a missing edge into an inferred fact.

### Reranking and context assembly
Ranks evidence for the requested question, balances evidence across required hops, removes duplicate text without losing source references and builds a bounded context package for the calling assistant.

### API and CLI
The API exposes query, explain-plan, health and readiness operations. The CLI validates configuration, lists cubes, dry-runs plans and executes evaluation datasets.

## 3. Data flow

1. Request enters with authenticated principal and correlation ID.
2. Security context is frozen for the request.
3. Query understanding extracts intent and candidate identifiers.
4. Planner chooses cubes and creates a bounded plan.
5. Plan validator checks capabilities, policies and hop budgets.
6. Execution engine calls adapters.
7. Adapters return source-native IDs, snippets/facts, revisions and source provenance.
8. Evidence service validates and normalizes results.
9. Coverage checker identifies unsupported hops and conflicting facts.
10. Context assembler returns evidence, citations, graph paths, limitations and execution trace.

## 4. GraphBuilder integration

GraphBuilder remains the system of record for the governed graph and review lifecycle. MultiCubeRAG must use GraphBuilder's documented API or read-only MCP surface. It must not write directly to GraphBuilder's database or graph store.

The adapter should:
- request approved facts only for normal answer generation;
- retain fact IDs, source document/chunk IDs, quotes, approver and approval timestamp where exposed;
- preserve graph path direction and relation type;
- pass product/version and caller scope filters;
- expose freshness and graph sync timestamps;
- distinguish no result from unavailable service;
- avoid treating proposed or rejected facts as approved evidence.

GraphBuilder's current README describes a retrieval API that combines index and graph evidence and a read-only MCP server. Prefer that stable retrieval contract when it satisfies the use case; use lower-level graph APIs only where path-level evidence is needed.

## 5. Azure AI Search integration

Use the existing index names or aliases and their configured field mappings. Do not copy vector fields, create shadow indexes or re-chunk content.

Each source configuration must define:
- service endpoint and authentication mode;
- index or alias;
- key field;
- searchable text fields;
- vector field and embedding deployment/model identity when vector search is used;
- product, version, document, chunk and source URL fields;
- filterable authorization and lifecycle fields;
- sortable paging key when scanning is needed.

Query-time retrieval should use hybrid search where supported and carry caller filters into every request. A cube can point to one or more indexes, and multiple cubes may share a physical index with different mandatory filters.

## 6. Siemens PLM cube boundaries

### NX
CAD parts, assemblies, features, occurrence/usage relationships, model metadata and revision context. A search hit alone does not prove assembly membership; that relationship must be retrieved from an authoritative source or approved graph fact.

### Teamcenter
Items, item revisions, BOM lines/occurrences, datasets, change objects, lifecycle state, release status, effectivity and configuration context.

### Capital
Electrical components, connectors, pins, wires, harnesses, splice/junctions and connectivity relationships.

### Engineering Knowledge
Manuals, technical publications, SOPs, standards, troubleshooting and validation procedures. Document citations retain page/topic/breadcrumb and version metadata.

## 7. Security and correctness

- Authorization is deny-by-default and enforced in every adapter.
- Never trust an LLM-generated filter as an authorization decision.
- Preserve tenant, principal, groups/roles, classification and source ACL constraints.
- Do not cross product, revision, configuration or effectivity boundaries without an explicit plan constraint.
- Graph traversal must re-check access for every returned node, edge and source.
- Distinguish authoritative source records from document-derived statements.
- Return conflicts and unknowns; do not silently choose one conflicting revision.
- Do not claim impact is exhaustive unless source coverage and traversal limits support that claim.
- All write operations remain outside the initial scope.

## 8. Operational controls

Every request has limits for maximum hops, maximum candidate cubes, maximum results per hop, total evidence tokens/bytes, total duration and concurrent adapter calls. Logs include correlation ID, plan ID, cube ID, adapter name, timings, retry count and outcome, but never secrets or unrestricted source text.

Metrics include plan validity, cube selection precision, per-hop recall, retrieval latency, evidence coverage, citation correctness, unsupported-answer rate and cost.

## 9. Non-goals

- Replacing GraphBuilder's graph construction and governance.
- Replacing Azure AI Search.
- Training a new embedding or reasoning model.
- Automatically changing Teamcenter/NX/Capital records.
- Claiming production Siemens integrations before credentials, schemas and contract tests exist.


## Independent RAG endpoint orchestration

A single user query may fan out to multiple independent RAG services. Product routing is configuration-driven, not hardcoded. For example, Designcenter can select its primary endpoint plus Simcenter, NX, knowledge-base articles and SXA training URLs. Teamcenter release profiles can select a release-specific primary endpoint plus matching patch/custom-content endpoints.

Each selected endpoint receives its own configured payload mapping. Common inputs include query, product, release/version, top_k, language and additional metadata filters, but endpoint-specific field names and response shapes may differ. The normalized output preserves chunk text, URL, product/version, language, metadata, source identity, rank, retrieval score and Cohere reranker score/name where supplied.

MultiCubeRAG performs bounded parallel fan-out, response normalization, provenance-preserving deduplication and rank-based fusion. It must not assume raw scores from independent rerankers are comparable. The default cross-endpoint fusion is RRF over endpoint-local ranks; no second Cohere reranking pass is performed.

The candidate pool and final context Top-K are separate limits. Keep every returned candidate until fusion and selection are complete. The source-aware selector gives each eligible endpoint one first-pass opportunity when context slots permit, then fills remaining slots by global RRF order. Eligibility is based on query-plan selection, successful retrieval, valid chunks and an optional endpoint-local quality gate. This is not a rigid per-source quota. See [evidence fusion and context selection](evidence-fusion-and-context-selection.md).

See [retrieval routing](retrieval-routing.md), [endpoint payload contract](endpoint-payload-contract.md) and [example registry](../config/retrieval-sources.example.yaml).


## 10. Hybrid RAG and ontology evidence

MultiCubeRAG treats document RAG and governed graph retrieval as complementary evidence sources. RAG endpoints return unstructured document chunks using their existing Azure AI Search and endpoint-local ranking/Cohere pipeline. The GraphBuilder adapter returns approved facts, graph paths and provenance through supported read-only contracts. Optional PLM adapters can return authoritative object metadata and relationships when their contracts are available.

The planner may execute independent document and graph retrieval hops concurrently, and dependent graph hops sequentially when an earlier result supplies identifiers for a later hop. Both result types are normalized into typed evidence variants, not flattened into a common relevance-score list.

For graph evidence, retain fact/edge IDs, subject-predicate-object, ordered path, approval state, source provenance and product/revision/effectivity metadata when exposed. For document evidence, retain original chunk text, document/chunk identity, URL, section/page, endpoint, source-local rank and native rerank metadata. Never invent missing fields.

Authorization, tenant, product, revision, effectivity and classification constraints are enforced before evidence is eligible for context. Graph paths must be supported by explicit source facts; vector similarity or document co-mention cannot create an engineering relationship. RAG endpoint lists are fused using endpoint-local ranks/RRF; Cohere scores are not compared with graph confidence, approval state or traversal depth. Conflicts and coverage gaps are returned explicitly.

The final answer context is a typed evidence bundle containing graph facts/paths and document chunks with distinct provenance and trust labels. See [hybrid RAG and ontology architecture](hybrid-rag-ontology.md) for the detailed flow, example and implementation sequence.
