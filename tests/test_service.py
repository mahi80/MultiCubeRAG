import asyncio
import json

import httpx
import pytest

from cuberag.auth import ApiKeyAuth
from cuberag.clients import AzureOpenAIEmbedder, AzureSearchClient, CohereReranker, UpstreamError
from cuberag.config import ConfigHolder
from cuberag.models import QueryRequest, RerankStatus, SourceStatus
from cuberag.service import CubeRAG


def docs(prefix, n):
    return [
        {"chunk_id": f"{prefix}-{i}", "content": f"{prefix} chunk {i}", "book_title": "BOM Guide", "@search.score": 0.5}
        for i in range(1, n + 1)
    ]


class FakeSearch:
    def __init__(self, data, fail=None, slow=None):
        self.data, self.fail, self.slow, self.calls = data, fail or {}, slow or set(), []

    async def search(self, index, **kw):
        self.calls.append((index, kw))
        if index in self.slow:
            await asyncio.sleep(1)
        if index in self.fail:
            raise UpstreamError(self.fail[index])
        return self.data.get(index, [])


class FakeEmbedder:
    async def embed(self, text):
        return [0.1, 0.2]


class FakeReranker:
    def __init__(self, fail=False):
        self.fail, self.seen = fail, None

    async def rerank(self, query, documents, top_n):
        if self.fail:
            raise UpstreamError("timeout")
        self.seen = documents
        # Reverse order to prove the reranker, not RRF, decides the final order.
        return [(i, 1.0 - i / 1000) for i in reversed(range(len(documents)))][:top_n]


def q(**kw):
    return QueryRequest(query="procurement in BOM", product="Designcenter", release="2612", **kw)


async def test_fans_out_in_parallel_reranks_and_returns_top_k(config):
    search = FakeSearch({"dc-index": docs("dc", 20), "nx-2612-index": docs("nx", 20), "sxa-index": docs("sxa", 20)})
    rr = FakeReranker()
    resp = await CubeRAG(ConfigHolder(config), search, FakeEmbedder(), rr).query(q(top_k=5))

    assert [c[0] for c in search.calls] == ["dc-index", "nx-2612-index", "sxa-index", "kb-index"]
    dc_call = search.calls[0][1]
    assert dc_call["odata_filter"] == "(sc_release_version eq '2612')"
    assert dc_call["vector"] == [0.1, 0.2] and dc_call["vector_field"] == "embedding"
    assert search.calls[2][1]["vector"] is None  # sxa has no vector field -> BM25 only
    assert dc_call["top"] == 20

    assert resp.candidates_retrieved == 60
    assert resp.rerank == RerankStatus.COMPLETED
    assert len(resp.results) == 5
    assert resp.results[0].rerank_score is not None
    assert len(rr.seen) == 60 and rr.seen[0].startswith("Designcenter | BOM Guide")
    assert all(s.status == SourceStatus.COMPLETED for s in resp.sources)


async def test_pool_is_capped_round_robin_across_indexes(config):
    config.defaults.rerank_pool_cap = 6
    search = FakeSearch({"dc-index": docs("dc", 20), "nx-2612-index": docs("nx", 20), "sxa-index": docs("sxa", 20)})
    rr = FakeReranker()
    await CubeRAG(ConfigHolder(config), search, None, rr).query(q())
    assert len(rr.seen) == 6
    assert sum("dc chunk" in d for d in rr.seen) == 2  # rank-based RRF spreads the cap fairly


async def test_failed_and_slow_indexes_do_not_sink_the_query(config):
    config.defaults.index_timeout_seconds = 0.05
    search = FakeSearch(
        {"dc-index": docs("dc", 3), "kb-index": docs("kb", 3)},
        fail={"nx-2612-index": "unauthorized"},
        slow={"sxa-index"},
    )
    resp = await CubeRAG(ConfigHolder(config), search, None, FakeReranker()).query(q())
    status = {s.index_id: s.status for s in resp.sources}
    assert status == {
        "designcenter": SourceStatus.COMPLETED,
        "nx-2612": SourceStatus.UNAUTHORIZED,
        "sxa": SourceStatus.TIMED_OUT,
        "kb": SourceStatus.COMPLETED,
    }
    assert len(resp.results) == 6
    assert any("incomplete" in w for w in resp.warnings)


async def test_rerank_failure_falls_back_honestly(config):
    search = FakeSearch({"dc-index": docs("dc", 3)})
    resp = await CubeRAG(ConfigHolder(config), search, None, FakeReranker(fail=True)).query(q())
    assert resp.rerank == RerankStatus.FAILED
    assert [c.chunk_id for c in resp.results][:1] == ["dc-1"]
    assert any("rerank failed" in w for w in resp.warnings)


async def test_no_embedder_means_bm25_with_warning(config):
    search = FakeSearch({"dc-index": docs("dc", 1)})
    resp = await CubeRAG(ConfigHolder(config), search, None, None).query(q())
    assert resp.rerank == RerankStatus.NOT_CONFIGURED
    assert any("BM25" in w for w in resp.warnings)
    assert search.calls[0][1]["vector"] is None


async def test_duplicate_chunk_in_one_index_keeps_best_rank(config):
    d = docs("dc", 2)
    d.append(dict(d[0]))
    resp = await CubeRAG(ConfigHolder(config), FakeSearch({"dc-index": d}), None, None).query(q())
    assert [c.chunk_id for c in resp.results] == ["dc-1", "dc-2"]


# ---- HTTP clients against mocked Azure / Cohere -----------------------------------------


async def test_azure_search_client_sends_hybrid_body():
    seen = {}

    def handler(request: httpx.Request):
        seen["url"], seen["headers"], seen["body"] = str(request.url), request.headers, json.loads(request.content)
        return httpx.Response(200, json={"value": [{"chunk_id": "c1", "content": "x", "@search.score": 1.2}]})

    async with httpx.AsyncClient(transport=httpx.MockTransport(handler)) as http:
        client = AzureSearchClient(http, "https://svc.search.windows.net/", ApiKeyAuth("k"), "2024-07-01")
        out = await client.search(
            "idx",
            text="bom",
            top=20,
            select=["chunk_id", "content"],
            odata_filter="(a eq 'b')",
            vector=[0.1],
            vector_field="embedding",
        )
    assert out[0]["chunk_id"] == "c1"
    assert seen["url"] == "https://svc.search.windows.net/indexes/idx/docs/search?api-version=2024-07-01"
    assert seen["headers"]["api-key"] == "k"
    assert seen["body"]["filter"] == "(a eq 'b')"
    assert seen["body"]["vectorQueries"] == [{"kind": "vector", "vector": [0.1], "fields": "embedding", "k": 20}]


@pytest.mark.parametrize("status,kind", [(403, "unauthorized"), (429, "throttled"), (500, "http_500")])
async def test_azure_search_errors_are_bounded(status, kind):
    transport = httpx.MockTransport(lambda r: httpx.Response(status, text="secret upstream detail"))
    async with httpx.AsyncClient(transport=transport) as http:
        client = AzureSearchClient(http, "https://svc", ApiKeyAuth("k"), "v")
        with pytest.raises(UpstreamError) as err:
            await client.search("idx", text="x", top=1, select=["a"])
    assert err.value.kind == kind and "secret" not in str(err.value)


async def test_embedder_and_cohere_clients():
    def handler(request: httpx.Request):
        if "/embeddings" in request.url.path:
            assert request.url.path == "/openai/deployments/emb-dep/embeddings"
            return httpx.Response(200, json={"data": [{"embedding": [1.0, 2.0]}]})
        body = json.loads(request.content)
        assert request.url.path == "/v2/rerank" and body["model"] == "rerank-v3.5" and body["top_n"] == 2
        assert request.headers["authorization"] == "Bearer ck"
        return httpx.Response(
            200, json={"results": [{"index": 1, "relevance_score": 0.9}, {"index": 0, "relevance_score": 0.1}]}
        )

    async with httpx.AsyncClient(transport=httpx.MockTransport(handler)) as http:
        emb = AzureOpenAIEmbedder(http, "https://aoai", "emb-dep", ApiKeyAuth("k"), "2024-10-21")
        assert await emb.embed("x") == [1.0, 2.0]
        rr = CohereReranker(http, "https://cohere", "ck", "rerank-v3.5", "/v2/rerank", 5)
        assert await rr.rerank("q", ["a", "b"], 2) == [(1, 0.9), (0, 0.1)]


async def test_cohere_out_of_range_index_is_rejected():
    transport = httpx.MockTransport(
        lambda r: httpx.Response(200, json={"results": [{"index": 7, "relevance_score": 1}]})
    )
    async with httpx.AsyncClient(transport=transport) as http:
        rr = CohereReranker(http, "https://cohere", "ck", "m", "/v2/rerank", 5)
        with pytest.raises(UpstreamError):
            await rr.rerank("q", ["a"], 1)
