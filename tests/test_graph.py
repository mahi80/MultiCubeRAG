import json
import re

import httpx
import pytest
from conftest import YAML

from cuberag.auth import BearerAuth
from cuberag.clients import GraphBuilderClient, UpstreamError
from cuberag.config import ClientConfig, ConfigHolder
from cuberag.models import GraphStatus, QueryRequest
from cuberag.service import CubeRAG

# designcenter + nx-2612 + teamcenter in workspace "siemens"; kb in its own workspace.
GRAPH_YAML = (
    YAML.replace(
        "    release_filter: true\n    fields: { chunk_id: chunk_id, content: content, title: title,",
        "    release_filter: true\n    graph_workspace: siemens\n    graph_source: dc-docs\n"
        "    fields: { chunk_id: chunk_id, content: content, title: title,",
    )
    .replace("    azure_index: nx-2612-index\n", "    azure_index: nx-2612-index\n    graph_workspace: siemens\n")
    .replace("    azure_index: kb-index\n", "    azure_index: kb-index\n    graph_workspace: siemens-kb\n")
    .replace("    azure_index: tc-index\n", "    azure_index: tc-index\n    graph_workspace: siemens\n")
)


def doc(cid, book="BOM Guide", release="2612"):
    return {"chunk_id": cid, "content": f"text of {cid}", "book_title": book, "sc_release_version": release}


class StoreSearch:
    """Fake Azure: normal queries return `hits`; hydration (text='*') looks chunks up by id and
    honours the release and book-exclude parts of the filter."""

    def __init__(self, store, hits):
        self.store, self.hits, self.hydrations = store, hits, []

    async def search(self, index, *, text, top, select, odata_filter=None, vector=None, vector_field=None):
        if text != "*":
            return [self.store[index][c] for c in self.hits.get(index, [])]
        self.hydrations.append((index, odata_filter))
        ids = re.search(r"search\.in\(chunk_id, '([^']*)'", odata_filter).group(1).split("|")
        out = []
        for cid in ids:
            d = self.store[index].get(cid)
            if not d:
                continue
            m = re.search(r"sc_release_version eq '([^']*)'", odata_filter)
            if m and d.get("sc_release_version") != m.group(1):
                continue
            ex = re.search(r"not search\.in\(book_title, '([^']*)'", odata_filter)
            if ex and d.get("book_title") in ex.group(1).split("|"):
                continue
            out.append(d)
        return out[:top]


class FakeGraph:
    def __init__(self, by_ws, fail=None):
        self.by_ws, self.fail, self.bodies = by_ws, fail or {}, {}

    async def graph_retrieve(self, workspace, body, timeout):
        self.bodies[workspace] = body
        if workspace in self.fail:
            raise UpstreamError(self.fail[workspace])
        return self.by_ws.get(workspace, {"facts": [], "chunks": []})


def fact(fid, text="BOM —hasProcess→ Procurement"):
    return {
        "id": fid,
        "text": text,
        "relation": "hasProcess",
        "source": "BOM",
        "target": "Procurement",
        "confidence": 0.9,
        "applies_to": ["Designcenter 2612"],
    }


def ref(index, cid, facts, score):
    return {"index": index, "chunk_id": cid, "facts": facts, "score": score}


STORE = {
    "dc-index": {"dc-1": doc("dc-1"), "dc-2": doc("dc-2"), "dc-old": doc("dc-old", release="2506")},
    "nx-2612-index": {"nx-1": doc("nx-1"), "nx-7": doc("nx-7")},
    "sxa-index": {},
    "kb-index": {"kb-1": doc("kb-1"), "kb-legacy": doc("kb-legacy", book="Legacy Guide")},
    "tc-index": {"tc-1": doc("tc-1")},
}


@pytest.fixture
def gconfig():
    return ClientConfig.from_yaml(GRAPH_YAML)


def q():
    return QueryRequest(query="procurement in BOM", product="Designcenter", release="2612", top_k=20)


async def test_graph_chunks_are_hydrated_merged_and_routed(gconfig):
    graph = FakeGraph(
        {
            "siemens": {
                "facts": [fact("F1"), fact("F2", "Manufacturing —uses→ BOM"), fact("F3")],
                "chunks": [
                    ref("dc-docs", "dc-1", ["F1"], 0.9),  # also an index hit -> found by both
                    ref("nx-2612-index", "nx-7", ["F1"], 0.8),  # graph-only -> added to pool
                    ref("dc-docs", "dc-old", ["F2"], 0.7),  # other release -> dropped by filter
                    ref("tc-index", "tc-1", ["F3"], 0.6),  # Teamcenter not routed for Designcenter
                ],
            },
            "siemens-kb": {
                "facts": [fact("F1", "Legacy —x→ y")],
                "chunks": [ref("kb-index", "kb-legacy", ["F1"], 0.95)],  # client excludes this book
            },
        }
    )
    search = StoreSearch(STORE, {"dc-index": ["dc-1", "dc-2"], "nx-2612-index": ["nx-1"]})
    resp = await CubeRAG(ConfigHolder(gconfig), search, None, None, graph).query(q())

    body = graph.bodies["siemens"]
    assert body["index_search"] is False and body["rerank"] is False and body["strict_scope"] is False

    g = resp.graph
    assert g.status == GraphStatus.COMPLETED
    assert (g.chunk_refs, g.dropped_not_routed, g.dropped_by_filter, g.hydrated) == (5, 1, 2, 2)

    by_id = {c.chunk_id: c for c in resp.results}
    assert by_id["dc-1"].found_by == ["graph", "index"] and by_id["dc-1"].graph_facts == ["siemens:F1"]
    assert by_id["nx-7"].found_by == ["graph"]
    assert "dc-old" not in by_id and "kb-legacy" not in by_id and "tc-1" not in by_id
    # Found by both lists -> ranked above single-list chunks.
    assert resp.results[0].chunk_id == "dc-1"

    # Hydration reused the plan's filter (release on primary, book exclude on kb).
    filters = dict(search.hydrations)
    assert filters["dc-index"].startswith("(sc_release_version eq '2612') and ")
    assert "not search.in(book_title, 'Legacy Guide'" in filters["kb-index"]

    # Only facts backing returned chunks; never the excluded book's or unrouted index's facts.
    assert {f.id for f in resp.facts} == {"siemens:F1"}


async def test_graph_failure_keeps_index_results(gconfig):
    graph = FakeGraph({}, fail={"siemens": "unauthorized", "siemens-kb": "timeout"})
    search = StoreSearch(STORE, {"dc-index": ["dc-1"]})
    resp = await CubeRAG(ConfigHolder(gconfig), search, None, None, graph).query(q())
    assert resp.graph.status == GraphStatus.FAILED
    assert {w.workspace: w.status.value for w in resp.graph.workspaces} == {
        "siemens": "unauthorized",
        "siemens-kb": "timed_out",
    }
    assert [c.chunk_id for c in resp.results] == ["dc-1"]
    assert any("ontology retrieval failed" in w for w in resp.warnings)


async def test_one_workspace_failing_is_partial(gconfig):
    graph = FakeGraph(
        {"siemens": {"facts": [fact("F1")], "chunks": [ref("dc-docs", "dc-2", ["F1"], 1)]}},
        fail={"siemens-kb": "http_500"},
    )
    resp = await CubeRAG(ConfigHolder(gconfig), StoreSearch(STORE, {}), None, None, graph).query(q())
    assert resp.graph.status == GraphStatus.PARTIAL
    assert [c.chunk_id for c in resp.results] == ["dc-2"]


async def test_graph_statuses_when_off(config, gconfig):
    search = StoreSearch(STORE, {"dc-index": ["dc-1"]})
    assert (
        await CubeRAG(ConfigHolder(config), search, None, None, FakeGraph({})).query(q())
    ).graph.status == GraphStatus.NO_GRAPH_INDEXES
    assert (await CubeRAG(ConfigHolder(gconfig), search).query(q())).graph.status == GraphStatus.NOT_CONFIGURED
    gconfig.graph.enabled = False
    graph = FakeGraph({})
    assert (
        await CubeRAG(ConfigHolder(gconfig), search, None, None, graph).query(q())
    ).graph.status == GraphStatus.DISABLED
    assert graph.bodies == {}


async def test_single_workspace_keeps_plain_fact_ids():
    cfg = ClientConfig.from_yaml(GRAPH_YAML.replace("graph_workspace: siemens-kb", "graph_workspace: siemens"))
    graph = FakeGraph({"siemens": {"facts": [fact("F1")], "chunks": [ref("kb-index", "kb-1", ["F1"], 1)]}})
    resp = await CubeRAG(ConfigHolder(cfg), StoreSearch(STORE, {}), None, None, graph).query(q())
    assert [f.id for f in resp.facts] == ["F1"] and resp.results[0].graph_facts == ["F1"]


def test_config_rejects_bad_graph_mapping():
    with pytest.raises(ValueError):
        ClientConfig.from_yaml(
            GRAPH_YAML.replace(
                "    graph_workspace: siemens\n    graph_source: dc-docs\n", "    graph_source: dc-docs\n"
            )
        )
    with pytest.raises(ValueError):
        ClientConfig.from_yaml(GRAPH_YAML.replace("graph_source: dc-docs", "graph_source: nx-2612-index"))


async def test_graphbuilder_client_http():
    seen = {}

    def handler(request: httpx.Request):
        if request.url.path.endswith("/missing/graph/retrieve"):
            return httpx.Response(404, json={"detail": "workspace 'missing' not found"})
        seen["path"], seen["auth"], seen["body"] = (
            request.url.path,
            request.headers["authorization"],
            json.loads(request.content),
        )
        return httpx.Response(200, json={"entities": [], "facts": [], "chunks": [], "prompt": "", "stats": {}})

    async with httpx.AsyncClient(transport=httpx.MockTransport(handler)) as http:
        client = GraphBuilderClient(http, "https://gb.example/", BearerAuth("tok"))
        out = await client.graph_retrieve("siemens", {"question": "q"}, 5)
        assert out["chunks"] == []
        assert seen["path"] == "/api/workspaces/siemens/graph/retrieve" and seen["auth"] == "Bearer tok"
        with pytest.raises(UpstreamError) as err:
            await client.graph_retrieve("missing", {}, 5)
        assert err.value.kind == "workspace_or_route_not_found"


async def test_contract_with_real_graphbuilder_response():
    """Fixture captured from GraphBuilder's real /graph/retrieve (feat/multicuberag-graph-retrieval)
    on its own test workspace. Fails if either side changes the contract."""
    from pathlib import Path

    data = json.loads((Path(__file__).parent / "fixtures" / "graphbuilder_graph_retrieve.json").read_text())
    cfg = ClientConfig.from_yaml("""
client_id: contract
indexes:
  - {id: bank-2406, azure_index: bank-2406-index, product: Bank, release: "2406",
     graph_workspace: bank, graph_source: bank-2406, fields: {chunk_id: chunk_id, content: content}}
  - {id: bank-2412, azure_index: bank-2412-index, product: Bank, release: "2412",
     graph_workspace: bank, graph_source: bank-2412, fields: {chunk_id: chunk_id, content: content}}
routing:
  - {product: Bank, release: "2406", additional_indexes: [bank-2412]}
""")
    store = {
        "bank-2406-index": {c["chunk_id"]: doc(c["chunk_id"]) for c in data["chunks"] if c["index"] == "bank-2406"},
        "bank-2412-index": {c["chunk_id"]: doc(c["chunk_id"]) for c in data["chunks"] if c["index"] == "bank-2412"},
    }
    req = QueryRequest(query="Who regulates HDFC Bank?", product="Bank", release="2406", top_k=20)
    resp = await CubeRAG(ConfigHolder(cfg), StoreSearch(store, {}), None, None, FakeGraph({"bank": data})).query(req)

    assert resp.graph.status == GraphStatus.COMPLETED
    assert resp.graph.chunk_refs == len(data["chunks"]) and resp.graph.hydrated == len(data["chunks"])
    assert all(c.found_by == ["graph"] and c.graph_facts for c in resp.results)
    assert any("regulatedBy" in f.text for f in resp.facts)
