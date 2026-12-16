# MultiCubeRAG

**A Rust-first multi-cube retrieval and reasoning engine that combines existing search indexes with governed knowledge graphs.**

MultiCubeRAG is the query-time intelligence layer. It does not replace document ingestion, ontology governance, entity resolution, provenance capture, or graph construction already implemented in [GraphBuilder](https://github.com/mahi80/GraphBuilder).

## Repository responsibilities

| Project | Owns | Does not own |
|---|---|---|
| [GraphBuilder](https://github.com/mahi80/GraphBuilder) | Document/database ingestion, ontology, entity and relation extraction, evidence verification, SME approval, entity resolution, temporal facts, graph persistence, audit, graph APIs and read-only MCP | Multi-cube query planning and cross-cube orchestration |
| **MultiCubeRAG** | Cube registry, query understanding, multi-hop planning, retrieval execution, evidence fusion, answer context and evaluation | Rebuilding GraphBuilder, copying source vectors, replacing Azure AI Search |
| Siemens PLM integrations | NX, Teamcenter, Capital and other enterprise source/API connections | Owning authoritative PLM records |

## Design principles

1. Reuse before rebuild. Integrate GraphBuilder through supported retrieval/API/MCP contracts. Do not duplicate its ontology builder, approval queue, audit ledger, graph writer or entity-resolution pipeline.
2. Rust-first runtime. The MultiCubeRAG query engine is a Cargo workspace. Python is not a runtime dependency of this repository.
3. Keep source systems authoritative. Existing independent RAG services remain responsible for their complete retrieval pipeline: Azure AI Search BM25/vector hybrid retrieval, Azure RRF/semantic ranking and Cohere reranking where configured. MultiCubeRAG routes to those services and consumes their returned chunks; it does not reimplement their retrieval or reranking.
4. No forced re-indexing. Connect to existing Azure AI Search indexes and aliases. Do not copy embeddings or re-chunk source documents just to create cubes.
5. Evidence before synthesis. Every answer claim must be traceable to source chunks and/or approved graph facts. Missing evidence produces an explicit coverage gap.
6. Plan dynamically. Select only relevant cubes and execute only the hops needed to answer the question.
7. Security at every hop. Carry tenant, user, role, customer, product, version, configuration and classification filters through every adapter. Never broaden access during graph traversal.
8. Read-only by default. Retrieval may explain change impact; it must not mutate PLM records or trigger engineering workflows.
9. Provider-neutral interfaces. Azure OpenAI is a supported provider, not a hard-coded dependency of core planning.
10. Measure against baseline RAG. No quality improvement is assumed until evaluated on representative questions.

## Target architecture

    Client / Siemens PLM Copilot / Agent
                    |
              REST API / MCP
                    |
            MultiCubeRAG API
                    |
          Query Understanding
                    |
           Cube Registry + Planner
                    |
           Multi-hop Execution Engine
              /       |        \
             /        |         \
    Independent RAG endpoints   GraphBuilder   PLM source adapters
 (Azure+RRF+Cohere)       governed facts  NX / Teamcenter / Capital
             \\        |         /
              \\       |        /
               Evidence Fusion
                     |
         Coverage + Provenance Check
                     |
           Answer Context / citations
                     |
          Calling assistant / LLM

Each independently deployed RAG endpoint owns its own Azure AI Search indexes and its existing BM25/vector retrieval, Azure RRF/semantic ranking and Cohere reranking pipeline. MultiCubeRAG sends a configured request to each selected endpoint and consumes the already-retrieved/reranked chunks. It may fan out to several endpoints for one query. GraphBuilder remains a separate governed graph construction and management system and can be configured as one retrieval source when required.

## Hybrid RAG + ontology: complementary evidence

MultiCubeRAG is designed to combine existing RAG endpoints with GraphBuilder's governed ontology/knowledge graph. RAG retrieves unstructured documents and procedures; graph retrieval supplies explicit, typed engineering relationships and approved facts. MultiCubeRAG plans and orchestrates both, then builds a typed, provenance-preserving evidence context.

For example, an impact-analysis question can use graph paths to establish Connector → Harness → Assembly relationships, while RAG retrieves the applicable change bulletin and release-specific validation procedure. A document co-mention or vector similarity score is never treated as proof of an engineering relationship. Graph facts retain their approval state, fact/edge IDs, source provenance and revision/effectivity context; document chunks retain their original text and citations.

**Do not collapse graph confidence/approval and Cohere relevance scores into one score.** Apply authorization and revision constraints first, preserve graph paths as structured evidence, fuse independent RAG endpoint lists by source-local rank/RRF, and report missing or conflicting evidence explicitly.

See [Hybrid RAG and ontology architecture](docs/hybrid-rag-ontology.md) for the flow diagram, connector-change example, common evidence contract, fusion rules and implementation sequence.

## Cross-source evidence consolidation

The endpoint candidate pool and final answer-context Top-K are separate limits. For example, a Designcenter query can request up to 20 already-reranked chunks from each of six configured sources (Designcenter, Simcenter, NX, Polarion, KB and SXA) before selecting the final context.

MultiCubeRAG preserves the full text and provenance of every returned candidate, deduplicates only on stable chunk identity, and uses rank-based RRF rather than comparing raw Cohere scores across endpoints. A source-aware first selection pass gives each eligible source a chance to contribute when the final context has enough slots; remaining slots are filled by fused rank. This is not a rigid quota, and MultiCubeRAG does not run Cohere a second time.

See [evidence fusion and context selection](docs/evidence-fusion-and-context-selection.md) and [retrieval routing](docs/retrieval-routing.md).

### How an existing RAG API plugs into MultiCubeRAG

**The existing endpoint remains the retrieval system. MultiCubeRAG becomes the fan-out and cross-endpoint orchestration layer.** You do not need to replace the current payload-driven API or migrate its Azure AI Search indexes.

```mermaid
flowchart TD
    A[Client / Copilot] --> B[MultiCubeRAG API]
    B --> C[Query + product/version + filters]
    C --> D[Cube registry and routing profile]
    D --> E1[Designcenter RAG API]
    D --> E2[Simcenter RAG API]
    D --> E3[NX RAG API]
    D --> E4[Polarion RAG API]
    D --> E5[Knowledge Base RAG API]
    D --> E6[SXA Training RAG API]
    E1 --> F1[Azure AI Search: BM25 + vector/hybrid]
    E2 --> F2[Azure AI Search: BM25 + vector/hybrid]
    E3 --> F3[Azure AI Search: BM25 + vector/hybrid]
    E4 --> F4[Azure AI Search: BM25 + vector/hybrid]
    E5 --> F5[Azure AI Search: BM25 + vector/hybrid]
    E6 --> F6[Configured source retrieval]
    F1 --> G1[Azure RRF / semantic ranking]
    F2 --> G2[Azure RRF / semantic ranking]
    F3 --> G3[Azure RRF / semantic ranking]
    F4 --> G4[Azure RRF / semantic ranking]
    F5 --> G5[Azure RRF / semantic ranking]
    F6 --> G6[Endpoint ranking]
    G1 --> H1[Cohere rerank, if configured]
    G2 --> H2[Cohere rerank, if configured]
    G3 --> H3[Cohere rerank, if configured]
    G4 --> H4[Cohere rerank, if configured]
    G5 --> H5[Cohere rerank, if configured]
    G1 --> I[Endpoint returns ranked chunks]
    H1 --> I
    H2 --> I
    H3 --> I
    H4 --> I
    H5 --> I
    G6 --> I
    I --> J[MultiCubeRAG: normalize + preserve provenance]
    J --> K[Stable-identity deduplication]
    K --> L[Rank-based cross-endpoint RRF]
    L --> M[Source-aware final Top-K]
    M --> N[Evidence context + source coverage]
    N --> A
```

The diagram shows the **current/default contract**: each endpoint completes its own retrieval and optional Cohere reranking, then returns ranked chunks. MultiCubeRAG does not call Azure AI Search or Cohere directly in this mode. It merges endpoint result lists using source-local ranks, not incomparable raw scores.

### Request example

A client can keep using one normalized request shape. MultiCubeRAG maps it into each endpoint's existing payload schema (for example, `query` versus `question`, or `version` versus `product_version`).

```json
{
  "query": "How do I configure a Designcenter workflow?",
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
```

Example routing profile:
- Primary: Designcenter.
- Additional sources: Simcenter, NX, Polarion, Knowledge Base and SXA training.
- Candidate request: up to 20 chunks per endpoint.
- Final context: 8 chunks after consolidation.

With six successful endpoints, the candidate pool can contain up to 120 chunks before deduplication and final selection. Each result retains its endpoint, source/index, document/chunk identity, original text, URL, version, metadata, source-local rank and any endpoint-provided rerank metadata.

### Where Cohere runs: two distinct integration modes

| Mode | Flow | What must change |
|---|---|---|
| **A. Existing endpoint rerank (default; matches the current API contract)** | Azure retrieval and endpoint-local ranking → Cohere inside each endpoint (where configured) → MultiCubeRAG rank fusion and Top-K | MultiCubeRAG only needs HTTP fan-out, payload/response mappings and evidence fusion. No second Cohere pass. |
| B. One global Cohere rerank | Each endpoint returns a larger pre-Cohere candidate list → MultiCubeRAG merges/deduplicates → one Cohere call over the pooled candidates → final Top-K | Each existing endpoint must expose a retrieval-only / `rerank=false` mode (or a separate candidate API). MultiCubeRAG then needs a Cohere adapter, credentials, token budgeting and global rerank evaluation. |

**Do not silently implement Mode B against today's fully-reranked endpoint response.** If endpoint APIs only return post-Cohere results, a global Cohere pass would be a second rerank, not a replacement. Start with Mode A to preserve current behavior. Adopt Mode B only if the API owners explicitly expose pre-Cohere candidates and evaluation shows a measurable benefit.

### Developer integration checklist

1. Register each existing endpoint URL, auth reference, timeout, candidate limit and required/optional status in configuration.
2. Define per-endpoint request mappings from the normalized query fields and mandatory security filters.
3. Define response mappings for the result array, chunk ID, text, document/source identity, URL, product/version, metadata and rank.
4. Implement bounded asynchronous HTTP fan-out with timeout, retry and partial-failure handling.
5. Normalize results without truncating or rewriting original chunk text.
6. Deduplicate only on stable source/document/chunk identity; retain all source references.
7. Apply rank-based RRF and source-aware final context selection; return source coverage and failures.
8. Add contract tests using sanitized real endpoint responses, then integration tests against the deployed services.

**Current implementation boundary:** the repository documents and has initial Rust evidence-fusion logic, but production HTTP fan-out, endpoint-specific payload/response adapters and API wiring are still outstanding. The checklist above is the remaining integration work, not a claim that the live endpoints are already connected.

## Proposed workspace layout

    MultiCubeRAG/
    ├── Cargo.toml
    ├── Cargo.lock
    ├── rust-toolchain.toml
    ├── README.md
    ├── LICENSE
    ├── .gitignore
    ├── .env.example
    ├── config/
    │   ├── README.md
    │   ├── app.example.toml
    │   ├── cubes/
    │   │   ├── siemens-plm.example.yaml
    │   │   ├── nx.example.yaml
    │   │   ├── teamcenter.example.yaml
    │   │   ├── capital.example.yaml
    │   │   └── engineering-knowledge.example.yaml
    │   └── policies/
    │       └── retrieval.example.yaml
    ├── crates/
    │   ├── multicube-domain/          # IDs, query, cube, hop, evidence and result types
    │   ├── cube-registry/             # Cube definitions, capabilities, routing metadata
    │   ├── query-understanding/       # Intent, entities, constraints and query decomposition
    │   ├── query-planner/             # Cube selection, hop planning, plan validation
    │   ├── execution-engine/          # Bounded async plan execution and retry/cancellation
    │   ├── evidence/                  # Provenance, deduplication, conflict and coverage checks
    │   ├── reranking/                 # Evidence ranking and relevance fusion
    │   ├── llm-provider/              # Provider traits and Azure OpenAI implementation
    │   ├── adapters/
    │   │   ├── rag-endpoint/          # Configurable HTTP adapters for independent RAG services
    │   │   ├── graphbuilder/          # Approved-fact and graph-query integration
    │   │   ├── teamcenter/            # Read-only Teamcenter connector boundary
    │   │   ├── nx/                    # NX metadata/relationship connector boundary
    │   │   └── capital/               # Capital metadata/relationship connector boundary
    │   ├── api/                       # HTTP API, health, readiness and OpenAPI
    │   └── cli/                       # Inspect config, validate cubes, run evals
    ├── evals/
    │   ├── datasets/
    │   ├── baselines/
    │   ├── metrics/
    │   └── README.md
    ├── tests/
    │   ├── contract/
    │   ├── integration/
    │   ├── security/
    │   └── fixtures/
    ├── docs/
    │   ├── architecture.md
    │   ├── data-contracts.md
    │   ├── query-lifecycle.md
    │   ├── graphbuilder-integration.md
    │   ├── azure-ai-search-integration.md
    │   ├── siemens-plm-use-cases.md
    │   ├── security-and-governance.md
    │   ├── evaluation.md
    │   └── implementation-plan.md
    ├── deploy/
    │   ├── docker/
    │   └── azure/
    └── scripts/
        ├── check.sh
        └── run-local.sh

This is the target structure. Directories and adapters are introduced incrementally; a listed adapter is not a claim that a live Siemens endpoint is already connected.

## Cube model

A cube is a logical retrieval boundary, not necessarily a separate database or search service. It declares:
- identity and domain;
- entity types and relation types it can answer;
- source adapters and index/graph endpoints;
- product, version, tenant and security scope;
- supported retrieval operations;
- provenance and freshness requirements.

Initial Siemens logical cubes:
- **NX:** parts, features, assemblies, CAD metadata, revision and usage relationships.
- **Teamcenter:** items, item revisions, BOMs, datasets, change requests/orders, lifecycle and release status.
- **Capital:** components, connectors, wires, harnesses, pins and electrical relationships.
- **Engineering Knowledge:** manuals, SOPs, standards, troubleshooting and validation procedures.

A single physical source may serve more than one logical cube. The registry maps logical cubes to physical adapters and source scopes.

## Query lifecycle

1. Authenticate caller and establish immutable security context.
2. Parse question, product scope, identifiers, revision/configuration and requested answer type.
3. Select candidate cubes from registry capabilities.
4. Build a bounded, explainable multi-hop plan.
5. Validate every hop against cube capability, policy and execution budget.
6. Execute retrieval in parallel where dependencies allow; execute dependent hops sequentially.
7. Fan out to the selected independent RAG endpoints using endpoint-specific payload mappings (product, version, top_k, language, metadata filters and endpoint-specific fields). Each endpoint executes its existing complete retrieval/reranking pipeline and returns chunks; MultiCubeRAG does not call Azure Search or Cohere directly in this flow.
8. Normalize, deduplicate and rank evidence while preserving source identifiers and permissions.
9. Check coverage, conflicts, revision applicability and provenance.
10. Return structured evidence/context to the calling LLM or assistant. The caller generates the natural-language response with citations.

## Initial end-to-end use case

**Question:** A connector change in Capital is proposed. Which harnesses, Teamcenter BOM items and NX assemblies may be affected, and what approved validation procedures apply?

Expected plan:
1. Capital cube: resolve connector and find harness/wire relationships.
2. Teamcenter cube: map identified components to items, revisions and BOM occurrences.
3. NX cube: find assemblies using the corresponding items/parts.
4. Teamcenter cube: retrieve change status and configuration/revision context.
5. Engineering Knowledge cube: retrieve applicable approved validation procedures.
6. Evidence layer: return each relationship with source, revision, validity and access context.

The result is an evidence-backed impact assessment, not an automatic engineering change or release.

## Technology direction

- Rust stable + Cargo workspace + Tokio async runtime.
- Serde for typed contracts; thiserror for errors; tracing for observability.
- reqwest for REST integrations; adapter traits isolate provider-specific APIs.
- Axum for the service API.
- HTTP adapters for independent existing RAG endpoints; endpoint-specific request/response mappings. Azure AI Search and Cohere remain behind those endpoints.
- GraphBuilder API / read-only MCP contract for governed graph retrieval.
- Azure OpenAI through a provider adapter for query decomposition and optional synthesis.
- OpenTelemetry-compatible traces and structured logs.
- Docker for local integration; Azure deployment can align with the existing GraphBuilder environment.

No GPU or model training is required for the retrieval/orchestration path. Candle is not required for this service; it should only be introduced if a separately justified local model workload is added.

## Current implementation status

- GraphBuilder: existing implementation; see its README and feature documentation for capabilities and explicitly documented limitations.
- MultiCubeRAG: Rust workspace, initial product/index planner and typed search-hit contract; cross-endpoint RRF, stable-identity deduplication and source-aware Top-K selection are implemented in the adapters fusion module with unit tests.
- Not yet implemented end to end: independent RAG endpoint HTTP fan-out and payload/response adapters, production API wiring, runtime configuration validation, CI execution and benchmark results.
- MultiCubeRAG does not expose or invoke a Cohere reranker. Cohere reranking remains inside the independent RAG services.

See [Implementation plan](docs/implementation-plan.md) for staged delivery.
