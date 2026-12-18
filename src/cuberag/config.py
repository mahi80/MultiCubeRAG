"""Client-scoped retrieval configuration.

One YAML file per client: the Azure AI Search indexes (all on one search service),
optional per-product routing rules that add extra indexes, and default
include/exclude filters. Products without a routing rule search only their own index.
"""

from __future__ import annotations

import asyncio
import logging
from enum import StrEnum
from pathlib import Path

import yaml
from pydantic import BaseModel, Field, model_validator

log = logging.getLogger(__name__)


def norm(value: str) -> str:
    return value.strip().lower()


class RetrievalDefaults(BaseModel):
    candidates_per_index: int = Field(default=20, ge=1, le=100)
    final_top_k: int = Field(default=10, ge=1, le=100)
    rerank_pool_cap: int = Field(default=150, ge=1, le=1000)
    max_parallel_indexes: int = Field(default=8, ge=1, le=64)
    index_timeout_seconds: float = Field(default=10.0, gt=0, le=120)


class FieldMapping(BaseModel):
    chunk_id: str
    content: str
    title: str | None = None
    url: str | None = None
    book_title: str | None = None
    # Filterable release field, e.g. sc_release_version (`release` is not filterable).
    release: str | None = None
    language: str | None = None
    # Vector field for hybrid search, e.g. embedding. None = BM25 only on this index.
    vector: str | None = None


class IndexDef(BaseModel):
    id: str
    azure_index: str
    product: str
    # Release this index holds, or "*" for multi-release / release-independent content.
    release: str
    enabled: bool = True
    fields: FieldMapping
    # Fields callers may filter on. Anything else is rejected (blocks OData injection).
    filterable_fields: list[str] = Field(default_factory=list)
    # Filterable StringCollection fields (application, taskEnvironment...).
    collection_fields: list[str] = Field(default_factory=list)
    # Multi-release index: filter the PRIMARY search by the requested release.
    release_filter: bool = False
    # Ontology: GraphBuilder workspace holding this index's graph, and the GraphBuilder
    # source name for it (rag-sources `name`; defaults to azure_index). None = not in the graph.
    graph_workspace: str | None = None
    graph_source: str | None = None

    @property
    def graph_source_name(self) -> str:
        return self.graph_source or self.azure_index

    def select_fields(self) -> list[str]:
        f = self.fields
        names = [f.chunk_id, f.content, f.title, f.url, f.book_title, f.release, f.language]
        return list(dict.fromkeys(n for n in names if n))


class RoutingRule(BaseModel):
    product: str
    # None = every release of the product. A release-specific rule wins.
    release: str | None = None
    additional_indexes: list[str]


class FilterScope(StrEnum):
    INDEX = "index"  # default: titles usually belong to one index
    ALL = "all"


class FilterRule(BaseModel):
    product: str | None = None
    scope: FilterScope = FilterScope.INDEX
    index: str | None = None
    field: str
    include: list[str] = Field(default_factory=list)
    exclude: list[str] = Field(default_factory=list)


class GraphSettings(BaseModel):
    """Graph-only retrieval through GraphBuilder (approved facts -> supporting chunk ids)."""

    enabled: bool = True
    hops: int = Field(default=2, ge=1, le=2)
    k_entities: int = Field(default=8, ge=1, le=50)
    max_facts: int = Field(default=40, ge=1, le=200)
    max_chunks: int = Field(default=30, ge=1, le=50)
    timeout_seconds: float = Field(default=10.0, gt=0, le=60)


class ClientConfig(BaseModel):
    client_id: str
    defaults: RetrievalDefaults = Field(default_factory=RetrievalDefaults)
    indexes: list[IndexDef]
    routing: list[RoutingRule] = Field(default_factory=list)
    filters: list[FilterRule] = Field(default_factory=list)
    graph: GraphSettings = Field(default_factory=GraphSettings)

    def index(self, index_id: str) -> IndexDef | None:
        return next((i for i in self.indexes if i.id == index_id), None)

    @model_validator(mode="after")
    def _validate(self) -> ClientConfig:
        if not self.client_id.strip():
            raise ValueError("client_id is required")
        if not self.indexes:
            raise ValueError("config must list at least one index")

        ids: set[str] = set()
        product_releases: set[tuple[str, str]] = set()
        for idx in self.indexes:
            if idx.id in ids:
                raise ValueError(f"duplicate index id: {idx.id}")
            ids.add(idx.id)
            if not (idx.azure_index.strip() and idx.product.strip() and idx.release.strip()):
                raise ValueError(f"index {idx.id} needs azure_index, product and release")
            for c in idx.collection_fields:
                if c not in idx.filterable_fields:
                    raise ValueError(f"collection field {c} on {idx.id} must also be in filterable_fields")
            if idx.release_filter and idx.fields.release not in idx.filterable_fields:
                raise ValueError(f"index {idx.id} sets release_filter but fields.release is missing or not filterable")
            if idx.enabled:
                key = (norm(idx.product), norm(idx.release))
                if key in product_releases:
                    raise ValueError(f"two enabled indexes for product {idx.product} release {idx.release}")
                product_releases.add(key)

        graph_keys: set[tuple[str, str]] = set()
        for idx in self.indexes:
            if idx.graph_source and not idx.graph_workspace:
                raise ValueError(f"index {idx.id} sets graph_source without graph_workspace")
            if idx.graph_workspace:
                key = (idx.graph_workspace, idx.graph_source_name)
                if key in graph_keys:
                    raise ValueError(f"two indexes map to graph source {key[1]} in workspace {key[0]}")
                graph_keys.add(key)

        rule_keys: set[tuple[str, str | None]] = set()
        for rule in self.routing:
            key = (norm(rule.product), norm(rule.release) if rule.release else None)
            if key in rule_keys:
                raise ValueError(f"duplicate routing rule for {rule.product} release {rule.release}")
            rule_keys.add(key)
            for index_id in rule.additional_indexes:
                if index_id not in ids:
                    raise ValueError(f"routing rule for {rule.product} names unknown index {index_id}")

        for f in self.filters:
            if not f.include and not f.exclude:
                raise ValueError(f"filter on {f.field} has neither include nor exclude")
            if f.scope == FilterScope.INDEX:
                if not f.index:
                    raise ValueError(f"index-scoped filter on {f.field} must name an index")
                target = self.index(f.index)
                if target is None:
                    raise ValueError(f"filter names unknown index {f.index}")
                targets = [target]
            else:
                targets = self.indexes
            for idx in targets:
                if f.field not in idx.filterable_fields:
                    raise ValueError(f"field {f.field} is not filterable on index {idx.id}")
        return self

    @classmethod
    def from_yaml(cls, raw: str) -> ClientConfig:
        return cls.model_validate(yaml.safe_load(raw))

    @classmethod
    def load(cls, path: str | Path) -> ClientConfig:
        return cls.from_yaml(Path(path).read_text(encoding="utf-8"))


class ConfigHolder:
    """Holds the live config. Reloads swap it atomically; an invalid file keeps the last good one."""

    def __init__(self, config: ClientConfig, path: str | Path | None = None) -> None:
        self._config = config
        self.path = Path(path) if path else None

    @property
    def current(self) -> ClientConfig:
        return self._config

    def replace(self, config: ClientConfig) -> None:
        self._config = config

    def reload(self) -> bool:
        if not self.path:
            return False
        try:
            self._config = ClientConfig.load(self.path)
            return True
        except Exception as exc:  # keep serving the last valid config
            log.warning("client config reload failed; keeping previous config: %s", exc)
            return False

    async def reload_forever(self, every_seconds: float) -> None:
        while True:
            await asyncio.sleep(every_seconds)
            self.reload()
