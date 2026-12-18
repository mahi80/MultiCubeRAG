"""Query orchestration: plan -> embed once -> search selected indexes in parallel ->
dedupe + RRF-cap the pool -> Cohere rerank -> top_k chunks."""

from __future__ import annotations

import asyncio
import time
from typing import Any, Protocol

from .clients import UpstreamError
from .config import ConfigHolder, IndexDef
from .models import (
    Chunk,
    IndexRole,
    QueryRequest,
    QueryResponse,
    RerankStatus,
    RetrievalPlan,
    SelectedIndex,
    SourceExecution,
    SourceStatus,
)
from .planner import plan_query

RRF_K = 60
MAX_RERANK_DOC_CHARS = 8000


class Embedder(Protocol):
    async def embed(self, text: str) -> list[float]: ...


class Searcher(Protocol):
    async def search(
        self,
        index: str,
        *,
        text: str,
        top: int,
        select: list[str],
        odata_filter: str | None = None,
        vector: list[float] | None = None,
        vector_field: str | None = None,
    ) -> list[dict[str, Any]]: ...


class Reranker(Protocol):
    async def rerank(self, query: str, documents: list[str], top_n: int) -> list[tuple[int, float]]: ...


def _to_chunk(idx: IndexDef, doc: dict[str, Any], rank: int) -> Chunk | None:
    f = idx.fields
    chunk_id, content = doc.get(f.chunk_id), doc.get(f.content)
    if not chunk_id or not isinstance(content, str):
        return None

    def opt(name: str | None) -> str | None:
        value = doc.get(name) if name else None
        return value if isinstance(value, str) else None

    return Chunk(
        index_id=idx.id,
        azure_index=idx.azure_index,
        product=idx.product,
        chunk_id=str(chunk_id),
        content=content,
        title=opt(f.title),
        url=opt(f.url),
        book_title=opt(f.book_title),
        release=opt(f.release),
        language=opt(f.language),
        source_rank=rank,
        search_score=doc.get("@search.score"),
    )


def merge_and_cap(lists: list[list[Chunk]], role_order: dict[str, int], cap: int) -> list[Chunk]:
    """Dedupe on (index, chunk_id) keeping the best rank, score with rank-only RRF, keep top `cap`.
    Native search scores are never compared across indexes."""
    best: dict[tuple[str, str], Chunk] = {}
    for chunks in lists:
        for c in chunks:
            key = (c.index_id, c.chunk_id)
            if key not in best or c.source_rank < best[key].source_rank:
                best[key] = c
    for c in best.values():
        c.rrf_score = 1.0 / (RRF_K + c.source_rank)
    ordered = sorted(
        best.values(),
        key=lambda c: (-c.rrf_score, role_order.get(c.index_id, 99), c.index_id, c.chunk_id),
    )
    return ordered[:cap]


def _rerank_text(c: Chunk) -> str:
    head = " | ".join(x for x in (c.product, c.book_title, c.title) if x)
    text = f"{head}\n{c.content}" if head else c.content
    return text[:MAX_RERANK_DOC_CHARS]


class CubeRAG:
    def __init__(
        self,
        config: ConfigHolder,
        searcher: Searcher | None,
        embedder: Embedder | None = None,
        reranker: Reranker | None = None,
    ) -> None:
        self.config = config
        self.searcher = searcher
        self.embedder = embedder
        self.reranker = reranker

    def plan(self, req: QueryRequest) -> RetrievalPlan:
        return plan_query(self.config.current, req)

    async def _search_one(
        self, sel: SelectedIndex, idx: IndexDef, req: QueryRequest, vector: list[float] | None, top: int, timeout: float
    ) -> tuple[SourceExecution, list[Chunk]]:
        started = time.perf_counter()

        def done(status: SourceStatus, hits: int = 0, kind: str | None = None) -> SourceExecution:
            return SourceExecution(
                index_id=sel.id,
                status=status,
                hits=hits,
                elapsed_ms=int((time.perf_counter() - started) * 1000),
                error_kind=kind,
            )

        try:
            docs = await asyncio.wait_for(
                self.searcher.search(  # type: ignore[union-attr]
                    sel.azure_index,
                    text=req.query,
                    top=top,
                    select=idx.select_fields(),
                    odata_filter=sel.odata_filter,
                    vector=vector if idx.fields.vector else None,
                    vector_field=idx.fields.vector,
                ),
                timeout=timeout,
            )
        except TimeoutError:
            return done(SourceStatus.TIMED_OUT, kind="timeout"), []
        except UpstreamError as exc:
            status = {"unauthorized": SourceStatus.UNAUTHORIZED, "timeout": SourceStatus.TIMED_OUT}.get(
                exc.kind, SourceStatus.FAILED
            )
            return done(status, kind=exc.kind), []
        except Exception:
            return done(SourceStatus.FAILED, kind="internal"), []

        chunks = [c for rank, d in enumerate(docs, start=1) if (c := _to_chunk(idx, d, rank))]
        return done(SourceStatus.COMPLETED, hits=len(chunks)), chunks

    async def query(self, req: QueryRequest) -> QueryResponse:
        config = self.config.current
        plan = plan_query(config, req)
        warnings = list(plan.warnings)
        d = config.defaults

        if self.searcher is None:
            raise RuntimeError("Azure Search is not configured (AZURE_SEARCH_ENDPOINT)")

        vector = None
        needs_vector = any(config.index(s.id).fields.vector for s in plan.selected_indexes)  # type: ignore[union-attr]
        if needs_vector:
            if self.embedder is None:
                warnings.append("query embedding not configured; keyword (BM25) search only")
            else:
                try:
                    vector = await self.embedder.embed(req.query)
                except UpstreamError as exc:
                    warnings.append(f"query embedding failed ({exc.kind}); keyword (BM25) search only")

        semaphore = asyncio.Semaphore(d.max_parallel_indexes)

        async def bounded(sel: SelectedIndex):
            async with semaphore:
                idx = config.index(sel.id)
                assert idx is not None
                return await self._search_one(sel, idx, req, vector, plan.candidates_per_index, d.index_timeout_seconds)

        outcomes = await asyncio.gather(*(bounded(s) for s in plan.selected_indexes))
        sources = [o[0] for o in outcomes]
        lists = [o[1] for o in outcomes]
        retrieved = sum(len(x) for x in lists)

        for s in sources:
            if s.status != SourceStatus.COMPLETED:
                warnings.append(f"index {s.index_id} {s.status.value}; results are incomplete")

        role_order = {s.id: (0 if s.role == IndexRole.PRIMARY else i + 1) for i, s in enumerate(plan.selected_indexes)}
        pool = merge_and_cap(lists, role_order, d.rerank_pool_cap)

        rerank = RerankStatus.NOT_CONFIGURED
        results: list[Chunk]
        if pool and self.reranker is not None:
            try:
                ranked = await self.reranker.rerank(req.query, [_rerank_text(c) for c in pool], plan.final_top_k)
                results = []
                for i, score in ranked[: plan.final_top_k]:
                    chunk = pool[i]
                    chunk.rerank_score = score
                    results.append(chunk)
                rerank = RerankStatus.COMPLETED
            except UpstreamError as exc:
                rerank = RerankStatus.FAILED
                warnings.append(f"Cohere rerank failed ({exc.kind}); results ordered by per-index rank")
                results = pool[: plan.final_top_k]
        else:
            if pool:
                warnings.append("Cohere rerank not configured; results ordered by per-index rank")
            results = pool[: plan.final_top_k]

        return QueryResponse(
            plan=plan,
            sources=sources,
            candidates_retrieved=retrieved,
            rerank=rerank,
            results=results,
            warnings=warnings,
            debug={"pool_size": len(pool), "hybrid": vector is not None},
        )
