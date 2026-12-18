"""FastAPI app: /health, /ready, /api/plan, /api/query."""

from __future__ import annotations

import asyncio
import contextlib
import logging

import httpx
from fastapi import FastAPI, Request
from fastapi.responses import JSONResponse

from .auth import COGNITIVE_SCOPE, SEARCH_SCOPE, BearerAuth, EntraAuth, azure_auth
from .clients import AzureOpenAIEmbedder, AzureSearchClient, CohereReranker, GraphBuilderClient
from .config import ClientConfig, ConfigHolder
from .models import QueryRequest, QueryResponse, RetrievalPlan
from .planner import PlanError
from .service import CubeRAG
from .settings import Settings

log = logging.getLogger(__name__)


def build_service(settings: Settings, http: httpx.AsyncClient) -> CubeRAG:
    holder = ConfigHolder(ClientConfig.load(settings.client_config_path), settings.client_config_path)
    searcher = embedder = reranker = None
    if settings.search_endpoint:
        searcher = AzureSearchClient(
            http,
            settings.search_endpoint,
            azure_auth(settings.search_api_key, SEARCH_SCOPE),
            settings.search_api_version,
        )
    if settings.openai_endpoint and settings.openai_embedding_deployment:
        embedder = AzureOpenAIEmbedder(
            http,
            settings.openai_endpoint,
            settings.openai_embedding_deployment,
            azure_auth(settings.openai_api_key, COGNITIVE_SCOPE),
            settings.openai_api_version,
            settings.openai_embedding_dimensions,
        )
    if settings.cohere_endpoint and settings.cohere_api_key:
        reranker = CohereReranker(
            http,
            settings.cohere_endpoint,
            settings.cohere_api_key,
            settings.cohere_rerank_model,
            settings.cohere_rerank_path,
            settings.cohere_timeout_seconds,
        )
    graph = None
    if settings.graphbuilder_url:
        auth = None
        if settings.graphbuilder_token:
            auth = BearerAuth(settings.graphbuilder_token)
        elif settings.graphbuilder_entra_scope:
            auth = EntraAuth(settings.graphbuilder_entra_scope)
        graph = GraphBuilderClient(http, settings.graphbuilder_url, auth)
    return CubeRAG(holder, searcher, embedder, reranker, graph)


def create_app(service: CubeRAG | None = None, settings: Settings | None = None) -> FastAPI:
    settings = settings or Settings.from_env()

    @contextlib.asynccontextmanager
    async def lifespan(app: FastAPI):
        http = None
        if app.state.service is None:
            http = httpx.AsyncClient(timeout=httpx.Timeout(30.0, connect=5.0))
            app.state.service = build_service(settings, http)
        reload_task = None
        holder = app.state.service.config
        if holder.path and settings.config_reload_seconds > 0:
            reload_task = asyncio.create_task(holder.reload_forever(settings.config_reload_seconds))
        try:
            yield
        finally:
            if reload_task:
                reload_task.cancel()
            if http:
                await http.aclose()

    app = FastAPI(title="CubeRAG", version="0.3.0", lifespan=lifespan)
    app.state.service = service

    @app.exception_handler(PlanError)
    async def plan_error(_: Request, exc: PlanError) -> JSONResponse:
        return JSONResponse(status_code=exc.status_code, content={"error": exc.error, "detail": str(exc)})

    def svc(request: Request) -> CubeRAG:
        return request.app.state.service

    @app.get("/health")
    async def health() -> dict:
        return {"status": "ok", "service": "cuberag"}

    @app.get("/ready")
    async def ready(request: Request) -> JSONResponse:
        s = svc(request)
        cfg = s.config.current
        body = {
            "client_id": cfg.client_id,
            "indexes": len(cfg.indexes),
            "routing_rules": len(cfg.routing),
            "search_configured": s.searcher is not None,
            "embedding_configured": s.embedder is not None,
            "rerank_configured": s.reranker is not None,
            "graph_configured": s.graph is not None and cfg.graph.enabled,
        }
        ok = s.searcher is not None
        body["status"] = "ready" if ok else "not_ready"
        return JSONResponse(status_code=200 if ok else 503, content=body)

    @app.post("/api/plan", response_model=RetrievalPlan)
    async def plan(req: QueryRequest, request: Request) -> RetrievalPlan:
        return svc(request).plan(req)

    @app.post("/api/query", response_model=QueryResponse)
    async def query(req: QueryRequest, request: Request):
        s = svc(request)
        if s.searcher is None:
            return JSONResponse(
                status_code=503,
                content={"error": "not_configured", "detail": "Azure Search is not configured (AZURE_SEARCH_ENDPOINT)"},
            )
        return await s.query(req)

    return app


def app_factory() -> FastAPI:
    """Entry point: `uvicorn cuberag.api:app_factory --factory`."""
    logging.basicConfig(level=logging.INFO)
    return create_app()
