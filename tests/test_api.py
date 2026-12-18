from conftest import YAML
from fastapi.testclient import TestClient
from test_service import FakeReranker, FakeSearch, docs

from cuberag.api import create_app
from cuberag.config import ClientConfig, ConfigHolder
from cuberag.service import CubeRAG
from cuberag.settings import Settings


def client(config, searcher=None):
    service = CubeRAG(ConfigHolder(config), searcher, None, FakeReranker())
    return TestClient(create_app(service, Settings(config_reload_seconds=0)))


def test_health(config):
    with client(config) as c:
        assert c.get("/health").json()["status"] == "ok"


def test_plan_and_errors(config):
    with client(config) as c:
        r = c.post("/api/plan", json={"query": "bom", "product": "Designcenter", "release": "2612"})
        assert r.status_code == 200 and r.json()["selected_indexes"][1]["id"] == "nx-2612"
        r = c.post("/api/plan", json={"query": "x", "product": "Opcenter"})
        assert r.status_code == 404 and r.json()["error"] == "not_configured"
        assert c.post("/api/plan", json={"query": "  ", "product": "Teamcenter"}).status_code == 400


def test_query_without_search_is_503_and_not_ready(config):
    with client(config) as c:
        assert c.get("/ready").status_code == 503
        assert c.post("/api/query", json={"query": "x", "product": "Teamcenter"}).status_code == 503


def test_query_returns_reranked_chunks(config):
    with client(config, FakeSearch({"dc-index": docs("dc", 4)})) as c:
        r = c.post("/api/query", json={"query": "bom", "product": "Designcenter", "release": "2612", "top_k": 2})
    body = r.json()
    assert r.status_code == 200 and body["rerank"] == "completed" and len(body["results"]) == 2
    assert {s["index_id"] for s in body["sources"]} == {"designcenter", "nx-2612", "sxa", "kb"}


def test_config_reload_changes_routing(config):
    with client(config) as c:
        c.app.state.service.config.replace(
            ClientConfig.from_yaml(YAML.replace("[nx-2612, sxa, kb, polarion]", "[teamcenter]"))
        )
        r = c.post("/api/plan", json={"query": "x", "product": "Designcenter", "release": "2612"})
    assert [i["id"] for i in r.json()["selected_indexes"]] == ["designcenter", "teamcenter"]


def test_invalid_reload_keeps_last_good_config(config, tmp_path):
    path = tmp_path / "client.yaml"
    path.write_text(YAML)
    holder = ConfigHolder(ClientConfig.load(path), path)
    path.write_text("client_id: ''\nindexes: []\n")
    assert holder.reload() is False
    assert holder.current.client_id == "siemens"
