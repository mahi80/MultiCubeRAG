"""Query orchestration.

plan -> in parallel: (embed once -> search selected indexes) and (GraphBuilder graph-only ->
hydrate its chunk ids from the same indexes under the same filters) -> dedupe + RRF-cap the
pool -> Cohere rerank -> top_k chunks (+ the graph facts that support them)."""

from __future__ import annotations

import asyncio
import time
from typing import Any, Protocol

from .clients import UpstreamError
from .config import ClientConfig, ConfigHolder, IndexDef
from .models import (
    Chunk,
    GraphExecution,
    GraphFact,
    GraphStatus,
    GraphWorkspaceExecution,
    IndexRole,
    QueryRequest,
    QueryResponse,
    RerankStatus,
    RetrievalPlan,
    SelectedIndex,
    SourceExecution,
    SourceStatus,
)
from .planner import chunk_id_filter, plan_query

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


class GraphRetriever(Protocol):
    async def graph_retrieve(self, workspace: str, body: dict[str, Any], timeout: float) -> dict[str, Any]: ...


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


def merge_and_cap(
    lists: list[list[Chunk]], role_order: dict[str, int], cap: int, graph: list[Chunk] | None = None
) -> list[Chunk]:
    """Dedupe on (index, chunk_id) and score with rank-only RRF: one term per index list the chunk
    appears in (its best rank there), plus one for its graph rank. Keep the top `cap`.
    Native search scores are never compared across indexes."""
    best: dict[tuple[str, str], Chunk] = {}
    score: dict[tuple[str, str], float] = {}
    for chunks in lists:
        seen: set[tuple[str, str]] = set()
        for c in sorted(chunks, key=lambda x: x.source_rank):
            key = (c.index_id, c.chunk_id)
            if key in seen:
                continue
            seen.add(key)
            score[key] = score.get(key, 0.0) + 1.0 / (RRF_K + c.source_rank)
            if key not in best or c.source_rank < best[key].source_rank:
                best[key] = c
    for g in graph or []:
        key = (g.index_id, g.chunk_id)
        rank = g.graph_rank or g.source_rank
        if key in best:
            hit = best[key]
            hit.found_by = sorted(set(hit.found_by) | {"graph"})
            hit.graph_rank = rank
            hit.graph_facts = g.graph_facts
        else:
            best[key] = g
        score[key] = score.get(key, 0.0) + 1.0 / (RRF_K + rank)
    for key, c in best.items():
        c.rrf_score = score[key]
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
        graph: GraphRetriever | None = None,
    ) -> None:
        self.config = config
        self.searcher = searcher
        self.embedder = embedder
        self.reranker = reranker
        self.graph = graph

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

    async def _graph(
        self, config: ClientConfig, plan: RetrievalPlan, req: QueryRequest
    ) -> tuple[GraphExecution, list[Chunk], dict[str, GraphFact]]:
        g = config.graph
        if not g.enabled:
            return GraphExecution(status=GraphStatus.DISABLED), [], {}
        targets: dict[tuple[str, str], tuple[SelectedIndex, IndexDef]] = {}
        for sel in plan.selected_indexes:
            idx = config.index(sel.id)
            if idx and idx.graph_workspace:
                targets[(idx.graph_workspace, idx.graph_source_name)] = (sel, idx)
        if not targets:
            return GraphExecution(status=GraphStatus.NO_GRAPH_INDEXES), [], {}
        if self.graph is None:
            return GraphExecution(status=GraphStatus.NOT_CONFIGURED), [], {}

        workspaces = list(dict.fromkeys(ws for ws, _ in targets))
        multi = len(workspaces) > 1
        # Unscoped on purpose: routing and filters are enforced here, at hydration, for every
        # selected index. GraphBuilder's own product scope would drop cross-product facts.
        body = {
            "question": req.query,
            "k_entities": g.k_entities,
            "hops": g.hops,
            "max_facts": g.max_facts,
            "max_chunks": g.max_chunks,
            "strict_scope": False,
            "index_search": False,
            "use_graph_chunks": True,
            "rerank": False,
        }

        async def call(ws: str):
            started = time.perf_counter()
            ms = lambda: int((time.perf_counter() - started) * 1000)  # noqa: E731
            try:
                data = await asyncio.wait_for(self.graph.graph_retrieve(ws, body, g.timeout_seconds), g.timeout_seconds)
            except (TimeoutError, UpstreamError) as exc:
                kind = getattr(exc, "kind", "timeout")
                status = {"timeout": SourceStatus.TIMED_OUT, "unauthorized": SourceStatus.UNAUTHORIZED}.get(
                    kind, SourceStatus.FAILED
                )
                return GraphWorkspaceExecution(workspace=ws, status=status, elapsed_ms=ms(), error_kind=kind), None
            except Exception:
                return GraphWorkspaceExecution(
                    workspace=ws, status=SourceStatus.FAILED, elapsed_ms=ms(), error_kind="internal"
                ), None
            return GraphWorkspaceExecution(
                workspace=ws,
                status=SourceStatus.COMPLETED,
                chunks=len(data["chunks"]),
                facts=len(data["facts"]),
                elapsed_ms=ms(),
            ), data

        calls = await asyncio.gather(*(call(ws) for ws in workspaces))
        execs = [c[0] for c in calls]
        ex = GraphExecution(status=GraphStatus.COMPLETED, workspaces=execs)
        ok = [e.status == SourceStatus.COMPLETED for e in execs]
        if not any(ok):
            ex.status = GraphStatus.FAILED
            return ex, [], {}
        if not all(ok):
            ex.status = GraphStatus.PARTIAL

        def fid(ws: str, f: str) -> str:
            return f"{ws}:{f}" if multi else f

        facts: dict[str, GraphFact] = {}
        refs: list[tuple[float, int, SelectedIndex, IndexDef, str, list[str]]] = []
        order = 0
        for (_exe, data), ws in zip(calls, workspaces, strict=True):
            if data is None:
                continue
            for f in data["facts"]:
                try:
                    gf = GraphFact(
                        id=fid(ws, str(f["id"])),
                        workspace=ws,
                        text=str(f.get("text", "")),
                        relation=str(f.get("relation", "")),
                        source=str(f.get("source", "")),
                        target=str(f.get("target", "")),
                        confidence=float(f.get("confidence", 0.0)),
                        applies_to=[str(a) for a in f.get("applies_to", [])],
                    )
                except (KeyError, TypeError, ValueError):
                    continue
                facts[gf.id] = gf
            for ref in data["chunks"]:
                if not isinstance(ref, dict):
                    continue
                ex.chunk_refs += 1
                target = targets.get((ws, str(ref.get("index", ""))))
                chunk_id = str(ref.get("chunk_id", ""))
                if target is None or not chunk_id:
                    ex.dropped_not_routed += 1
                    continue
                if "|" in chunk_id:
                    ex.dropped_by_filter += 1
                    continue
                order += 1
                score = float(ref.get("score") or 0.0)
                refs.append((score, order, *target, chunk_id, [fid(ws, str(x)) for x in ref.get("facts", [])]))

        # One graph ranking across workspaces: GraphBuilder score, then its own order.
        refs.sort(key=lambda r: (-r[0], r[1]))
        ranked: list[tuple[SelectedIndex, IndexDef, str, list[str]]] = []
        seen: set[tuple[str, str]] = set()
        for _, _, sel, idx, chunk_id, fids in refs:
            if (sel.id, chunk_id) not in seen:
                seen.add((sel.id, chunk_id))
                ranked.append((sel, idx, chunk_id, fids))

        # Hydrate from Azure under the plan's own filters: excluded books / other releases stay out.
        by_index: dict[str, list[str]] = {}
        for sel, _, chunk_id, _ in ranked:
            by_index.setdefault(sel.id, []).append(chunk_id)
        docs: dict[tuple[str, str], dict[str, Any]] = {}

        async def hydrate(sel: SelectedIndex, idx: IndexDef, ids: list[str]) -> None:
            flt = f"({chunk_id_filter(idx, ids)})"
            if sel.odata_filter:
                flt = f"{sel.odata_filter} and {flt}"
            try:
                found = await asyncio.wait_for(
                    self.searcher.search(  # type: ignore[union-attr]
                        sel.azure_index, text="*", top=len(ids), select=idx.select_fields(), odata_filter=flt
                    ),
                    config.defaults.index_timeout_seconds,
                )
            except (TimeoutError, UpstreamError):
                ex.status = GraphStatus.PARTIAL
                return
            for d in found:
                cid = d.get(idx.fields.chunk_id)
                if cid is not None:
                    docs[(sel.id, str(cid))] = d

        sel_by_id = {sel.id: (sel, idx) for sel, idx, _, _ in ranked}
        await asyncio.gather(*(hydrate(*sel_by_id[i], ids) for i, ids in by_index.items()))

        chunks: list[Chunk] = []
        for rank, (sel, idx, chunk_id, fids) in enumerate(ranked, start=1):
            doc = docs.get((sel.id, chunk_id))
            chunk = _to_chunk(idx, doc, rank) if doc else None
            if chunk is None:
                ex.dropped_by_filter += 1
                continue
            chunk.search_score = None
            chunk.found_by = ["graph"]
            chunk.graph_rank = rank
            chunk.graph_facts = fids
            chunks.append(chunk)
        ex.hydrated = len(chunks)
        return ex, chunks, facts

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

        graph_task = asyncio.create_task(self._graph(config, plan, req))
        outcomes = await asyncio.gather(*(bounded(s) for s in plan.selected_indexes))
        graph_exec, graph_chunks, graph_facts = await graph_task
        sources = [o[0] for o in outcomes]
        lists = [o[1] for o in outcomes]
        retrieved = sum(len(x) for x in lists)

        for s in sources:
            if s.status != SourceStatus.COMPLETED:
                warnings.append(f"index {s.index_id} {s.status.value}; results are incomplete")

        role_order = {s.id: (0 if s.role == IndexRole.PRIMARY else i + 1) for i, s in enumerate(plan.selected_indexes)}
        pool = merge_and_cap(lists, role_order, d.rerank_pool_cap, graph_chunks)
        if graph_exec.status in (GraphStatus.PARTIAL, GraphStatus.FAILED):
            warnings.append(f"ontology retrieval {graph_exec.status.value}; graph results are incomplete")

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

        used = {f for c in results for f in c.graph_facts}
        return QueryResponse(
            plan=plan,
            sources=sources,
            candidates_retrieved=retrieved + len(graph_chunks),
            rerank=rerank,
            graph=graph_exec,
            results=results,
            facts=[f for fid, f in graph_facts.items() if fid in used],
            warnings=warnings,
            debug={"pool_size": len(pool), "hybrid": vector is not None, "graph_chunks": len(graph_chunks)},
        )
