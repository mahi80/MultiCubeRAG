# Typed evidence contract

MultiCubeRAG keeps heterogeneous evidence explicit. The core will expose a tagged evidence type (ported to Python with the graph adapter) with three variants:

- `document_chunk`: a normalized `SearchHit` from an independently operated RAG endpoint.
- `graph_fact`: one governed directed relationship returned by GraphBuilder.
- `graph_path`: an ordered sequence of graph nodes and directed fact edges.

## Document chunks

Document chunks retain the endpoint-local rank, native retrieval/reranker scores and the source references accumulated during deduplication. Cross-endpoint RRF remains a rank-only operation over document endpoint lists. Existing endpoint-owned Cohere reranking is not repeated.

## Graph facts and paths

Graph facts preserve workspace, stable fact/entity IDs, subject, relation, object, approval state, confidence, product/release applicability and supporting source chunk references. Graph paths preserve ordered node IDs and directed edges, plus the same scope and provenance.

GraphBuilder chunk references use the source index and original external chunk ID. They are not interchangeable with GraphBuilder internal chunk IDs.

Only `approved` graph facts or paths are eligible to be presented as approved graph evidence. Pending, rejected and unknown states remain distinguishable and must not be promoted by MultiCubeRAG.

## Fusion boundary

Graph confidence is not a document relevance score and is never added to a document RRF score. Graph facts and paths remain separate evidence variants. If a caller needs original source text for a graph fact, it must hydrate the referenced source chunk through the corresponding authorized document RAG source; graph metadata alone is not a substitute for source text.

## Authorization

The caller must authorize each document source before provider execution and re-check authorization when hydrating graph-referenced chunks. A GraphBuilder workspace viewer role is not proof that the end user may read every underlying document chunk. Never trust caller-supplied ACL filters or identity claims as the authorization decision.
