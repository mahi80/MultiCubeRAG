"""Request / response contracts."""

from __future__ import annotations

from enum import StrEnum
from typing import Any
from uuid import UUID, uuid4

from pydantic import BaseModel, Field


class RequestFilter(BaseModel):
    field: str
    include: list[str] = Field(default_factory=list)
    exclude: list[str] = Field(default_factory=list)
    # "index" (default; `index` required) or "all".
    scope: str | None = None
    index: str | None = None


class QueryRequest(BaseModel):
    """Product + release drive routing; nothing is inferred from query text."""

    query: str = Field(max_length=8000)
    product: str = Field(max_length=200)
    release: str | None = Field(default=None, max_length=100)
    top_k: int | None = None
    language: str | None = Field(default=None, max_length=20)
    filters: list[RequestFilter] = Field(default_factory=list, max_length=50)


class IndexRole(StrEnum):
    PRIMARY = "primary"
    ADDITIONAL = "additional"


class SelectedIndex(BaseModel):
    id: str
    azure_index: str
    product: str
    release: str
    role: IndexRole
    # OData $filter for the Azure query, and for chunk hydration of graph results.
    odata_filter: str | None = None


class SkippedIndex(BaseModel):
    id: str
    reason: str


class RetrievalPlan(BaseModel):
    plan_id: UUID = Field(default_factory=uuid4)
    client_id: str
    product: str
    release: str | None
    candidates_per_index: int
    final_top_k: int
    selected_indexes: list[SelectedIndex]  # primary first, then configured order
    skipped_indexes: list[SkippedIndex] = Field(default_factory=list)
    warnings: list[str] = Field(default_factory=list)


class SourceStatus(StrEnum):
    COMPLETED = "completed"
    FAILED = "failed"
    TIMED_OUT = "timed_out"
    UNAUTHORIZED = "unauthorized"


class SourceExecution(BaseModel):
    index_id: str
    status: SourceStatus
    hits: int = 0
    elapsed_ms: int = 0
    # Bounded category only; upstream bodies/URLs are never echoed (may hold secrets).
    error_kind: str | None = None


class Chunk(BaseModel):
    index_id: str
    azure_index: str
    product: str
    chunk_id: str
    content: str
    title: str | None = None
    url: str | None = None
    book_title: str | None = None
    release: str | None = None
    language: str | None = None
    source_rank: int  # 1-based position in its index's result list
    search_score: float | None = None  # native Azure score, never compared across indexes
    rrf_score: float = 0.0  # used only to cap the pool sent to the reranker
    rerank_score: float | None = None
    found_by: list[str] = Field(default_factory=lambda: ["index"])  # "index" and/or "graph"
    graph_rank: int | None = None  # position in the graph's chunk list, when found by the graph
    graph_facts: list[str] = Field(default_factory=list)  # ids of facts this chunk supports


class GraphFact(BaseModel):
    id: str
    workspace: str
    text: str
    relation: str
    source: str
    target: str
    confidence: float
    applies_to: list[str] = Field(default_factory=list)


class GraphStatus(StrEnum):
    COMPLETED = "completed"
    PARTIAL = "partial"
    FAILED = "failed"
    NOT_CONFIGURED = "not_configured"
    DISABLED = "disabled"
    NO_GRAPH_INDEXES = "no_graph_indexes"


class GraphWorkspaceExecution(BaseModel):
    workspace: str
    status: SourceStatus
    chunks: int = 0
    facts: int = 0
    elapsed_ms: int = 0
    error_kind: str | None = None


class GraphExecution(BaseModel):
    status: GraphStatus
    workspaces: list[GraphWorkspaceExecution] = Field(default_factory=list)
    chunk_refs: int = 0
    dropped_not_routed: int = 0  # chunk is in an index this request does not search
    dropped_by_filter: int = 0  # Azure did not return it under the plan's filters (excluded book, release...)
    hydrated: int = 0


class RerankStatus(StrEnum):
    COMPLETED = "completed"
    NOT_CONFIGURED = "not_configured"
    FAILED = "failed"


class QueryResponse(BaseModel):
    plan: RetrievalPlan
    sources: list[SourceExecution]
    candidates_retrieved: int
    rerank: RerankStatus
    graph: GraphExecution
    results: list[Chunk]
    facts: list[GraphFact] = Field(default_factory=list)  # only facts supporting returned chunks
    warnings: list[str] = Field(default_factory=list)
    debug: dict[str, Any] = Field(default_factory=dict)
