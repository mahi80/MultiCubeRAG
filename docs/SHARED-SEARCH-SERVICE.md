# Shared Azure AI Search service topology

## Current deployment assumption

All configured Siemens engineering indexes currently live in **one Azure AI Search service**. Configure the service connection once; configure each index as a separate logical catalog entry.

```text
One Azure AI Search service
  ├── NX index / release
  ├── Teamcenter index / release
  ├── Engineering Knowledge index
  └── Patch / custom indexes (when enabled)
```

This is a deployment topology, not a reason to collapse index metadata. Each index keeps its own:
- physical index name;
- product and release applicability;
- base / patch / custom kind and enablement;
- field mappings, vector field and semantic configuration;
- static filters, aliases, routing keywords and priority.

## Ownership boundary

- GraphBuilder owns the shared search-service connection used for index inspection/ingestion and graph construction. Its source catalog has a service-level `endpoint` and `api_key_env`, with multiple index entries beneath it. Prefer managed identity where the deployment supports it; keep keys in Key Vault/environment variables.
- Existing document RAG endpoints continue to own Azure AI Search retrieval and endpoint-local reranking. MultiCubeRAG calls those endpoints; it does not create one Azure client per index, query Azure directly, or call Cohere a second time.
- MultiCubeRAG plans logical index/product/release scope and consolidates ranked endpoint responses. A selected index is not itself an HTTP provider unless a verified endpoint contract explicitly says so.
- GraphBuilder graph retrieval is a separate graph-only evidence provider. Do not call its combined index+graph retrieval route in parallel with document RAG endpoints, because that would duplicate document retrieval.

## Configuration rule

Do not add `endpoint`, API keys, or Azure credentials to every `indexes[]` entry. The service endpoint and authentication reference are configured once at the owning GraphBuilder deployment boundary. MultiCubeRAG's index catalog remains a logical routing catalog; provider endpoint URLs and auth references are configured separately, once per independent RAG API.

## Onboarding another index on the same service

1. Confirm the physical index exists in the existing Azure AI Search service.
2. Verify its schema and ACL/filter requirements with the index owner.
3. Add one logical index entry with its actual name, product/release, fields and retrieval metadata.
4. Run GraphBuilder preflight/profile for that index and verify its data access.
5. Add/update the corresponding existing RAG endpoint's routing configuration if that endpoint needs to expose the new index.
6. Add representative evaluation questions and verify source coverage, citations and ACL enforcement.

No new Azure AI Search service or service-level credential is required for an additional index on the current shared service. A future second service would be an explicit topology change and should be modeled as a separate service connection, not silently inferred from index names.
