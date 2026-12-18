# Client config

CubeRAG routing is driven by one YAML file per client ([example](../config/client.example.yaml)).
The file is re-read every `CUBERAG_CONFIG_RELOAD_SECONDS` (default 300), so a client's
routing or filter change needs no code change or redeploy. If the new file is invalid, it is
logged and ignored, and the last valid config stays live.

## Routing

| Request | Indexes searched |
|---|---|
| Product **with** a routing rule (e.g. Designcenter) | Its own index, then the rule's `additional_indexes` in order |
| Product **without** a rule (most products) | Its own index only |

- The product and release come from the payload. Query text never selects a product.
- Product match is exact and case-insensitive (no substring matching).
- The primary index is the one configured for `(product, release)`; otherwise the product's `release: "*"` index.
- A release-specific rule (`release: "2506"`) wins over a product-wide rule.
- `release_filter: true` on a multi-release index filters the **primary** search by the requested release on `fields.release` (`sc_release_version`). It is never applied to additional indexes, whose release numbering may differ.
- Disabled additional indexes are reported in `skipped_indexes`.

## Include / exclude filters

Filters can be set in the client config (defaults) and in the request.

```json
"filters": [
  {"field": "book_title", "exclude": ["Old Guide"], "index": "kb"},
  {"field": "book_title", "include": ["BOM Guide", "Procurement Guide"], "scope": "all"}
]
```

| Rule | Behaviour |
|---|---|
| Scope | `index` (default, needs `index`) or `all` (every searched index where the field is filterable; a warning is added for the others) |
| Exclude vs include | Exclude wins |
| Config + request | Includes intersect and excludes add up, so a request can only narrow. It can never bring back a value the client excluded |
| Nothing left | If includes and excludes leave no allowed value, that index is skipped with a reason |
| Allowed fields | Only fields listed in the index's `filterable_fields` (blocks OData injection) |
| Collection fields | `application`, `taskEnvironment`... use `field/any(v: search.in(v, ...))` |
| Values | Single quotes are escaped; values may not contain `\|` (the `search.in` delimiter); max 100 values, 512 chars each |

Each selected index in the plan carries its final `odata_filter`. The same filter must be applied
when chunk text is fetched for graph (ontology) results, so the graph can't bring excluded
books back in.

## Ontology (graph) mapping

| Key | Where | Meaning |
|---|---|---|
| `graph_workspace` | index | GraphBuilder workspace that holds this index's ontology. Omit = index not in the graph |
| `graph_source` | index | GraphBuilder source name for the index (`name` in its rag-sources.yaml). Default: `azure_index` |
| `graph.*` | top level | `enabled`, `hops`, `k_entities`, `max_facts`, `max_chunks` (≤ 50), `timeout_seconds` |

One workspace for the whole client and one workspace per product both work: CubeRAG calls each distinct
workspace of the selected indexes in parallel. GraphBuilder's chunk ids must be the index's `chunk_id`
(its `fields.id`), since CubeRAG fetches them with `search.in(chunk_id, ...)`.

## Errors

| Case | HTTP |
|---|---|
| Blank query, bad `top_k`, unsafe filter, multi-release product without `release` | 400 |
| Product or release not configured | 404 |
