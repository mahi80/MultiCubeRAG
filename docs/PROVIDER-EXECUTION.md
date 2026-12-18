# Provider execution contract

> **Superseded (Dec 2026):** this describes the earlier design where independent RAG endpoints owned retrieval and reranking. CubeRAG now queries Azure AI Search indexes directly and Cohere does the final rerank. See the [README](../README.md) and [client config](CLIENT-CONFIG.md).


## What is implemented

`multicube-adapters::provider::run_bounded` is the shared asynchronous execution primitive for retrieval providers.

- Bounded concurrency (`max_parallel`, clamped to at least one).
- Per-provider deadline with timeout reported independently.
- Provider failure isolation: one failed provider does not cancel successful siblings.
- Explicit completed / failed / timed-out / unauthorized states.
- Stable output ordering by configured priority and provider ID, independent of network completion order.
- Bounded failure categories only. Raw provider response bodies, endpoint URLs and exception strings are not exposed in the public result.

The primitive deliberately accepts already-constructed provider futures. It does not decide which providers are authorized or build undocumented HTTP payloads.

## Security precondition

The caller MUST complete authorization before creating a provider future. In particular:
- authenticate the user at the SiEngineering gateway;
- derive tenant, user, workspace and source entitlements from trusted server-side identity claims;
- authorize each source independently;
- pass a short-lived, audience-scoped credential or service-to-service identity to the provider;
- ensure the provider independently enforces its own source/document ACLs;
- re-check authorization when hydrating graph-referenced document chunks.

A workspace-level GraphBuilder viewer role is not proof of access to every underlying Azure Search document. Never accept caller-supplied ACL filters or identity claims as authoritative.

The current SiEngineering gateway PR contains request forwarding and mocked tests, but it does not yet establish a verified identity-token propagation contract. Therefore this execution primitive is not wired to live providers and the API continues to return `planned_only`.

## Adapter contracts still to verify

### Independent document RAG providers

Before implementing an HTTP adapter for each existing document RAG service, capture its actual deployed:
- method, path and request schema;
- authentication mechanism and accepted audience/claims;
- mandatory ACL / tenant / classification filters;
- response schema and stable source, document and chunk identifiers;
- rank ordering and score semantics;
- product/release metadata and pagination behavior.

The adapter must preserve the endpoint's ranking as received. It must not call Azure AI Search or Cohere independently, and must not compare native scores between providers.

### GraphBuilder

The graph-only route proposed in GraphBuilder PR #2 is:

`POST /api/workspaces/{workspace}/graph/retrieve`

Its request is the existing `ContextRequest` (not the document RAG request). The server forces `index_search=false`. Its `ContextResponse` returns entities, approved facts, source chunk references and stats. Graph evidence must remain distinct from document chunks. Use the external source index + external chunk ID pair for downstream chunk hydration, not GraphBuilder's internal chunk ID.

This adapter remains gated until PR #2 is merged/deployed and its service-to-service authentication is verified.

## API readiness semantics

`/health` means the process is alive. `/ready` currently means the catalog loaded. Neither endpoint means retrieval providers are configured, authorized or reachable. `/api/query` must not report retrieval success until the execution pipeline is wired and provider outcomes are returned explicitly.
