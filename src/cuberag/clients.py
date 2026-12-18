"""HTTP clients: Azure OpenAI embeddings, Azure AI Search, Cohere rerank."""

from __future__ import annotations

from typing import Any

import httpx

from .auth import HeaderProvider


class UpstreamError(Exception):
    """Bounded error category only; never carries upstream bodies (may hold secrets)."""

    def __init__(self, kind: str) -> None:
        super().__init__(kind)
        self.kind = kind


def _raise_for(response: httpx.Response) -> None:
    if response.status_code in (401, 403):
        raise UpstreamError("unauthorized")
    if response.status_code == 429:
        raise UpstreamError("throttled")
    if response.status_code >= 400:
        raise UpstreamError(f"http_{response.status_code}")


class AzureOpenAIEmbedder:
    def __init__(
        self,
        http: httpx.AsyncClient,
        endpoint: str,
        deployment: str,
        auth: HeaderProvider,
        api_version: str,
        dimensions: int | None = None,
    ) -> None:
        self._http = http
        self._url = f"{endpoint.rstrip('/')}/openai/deployments/{deployment}/embeddings"
        self._auth = auth
        self._api_version = api_version
        self._dimensions = dimensions

    async def embed(self, text: str) -> list[float]:
        body: dict[str, Any] = {"input": text}
        if self._dimensions:
            body["dimensions"] = self._dimensions
        try:
            r = await self._http.post(
                self._url, params={"api-version": self._api_version}, json=body, headers=await self._auth.headers()
            )
        except httpx.HTTPError as exc:
            raise UpstreamError("network") from exc
        _raise_for(r)
        try:
            return r.json()["data"][0]["embedding"]
        except (ValueError, KeyError, IndexError, TypeError) as exc:
            raise UpstreamError("invalid_response") from exc


class AzureSearchClient:
    """One search service, many indexes. Hybrid = BM25 text + vector; Azure fuses them with RRF."""

    def __init__(self, http: httpx.AsyncClient, endpoint: str, auth: HeaderProvider, api_version: str) -> None:
        self._http = http
        self._endpoint = endpoint.rstrip("/")
        self._auth = auth
        self._api_version = api_version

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
    ) -> list[dict[str, Any]]:
        body: dict[str, Any] = {"search": text, "top": top, "select": ",".join(select), "queryType": "simple"}
        if odata_filter:
            body["filter"] = odata_filter
        if vector is not None and vector_field:
            body["vectorQueries"] = [{"kind": "vector", "vector": vector, "fields": vector_field, "k": top}]
        try:
            r = await self._http.post(
                f"{self._endpoint}/indexes/{index}/docs/search",
                params={"api-version": self._api_version},
                json=body,
                headers=await self._auth.headers(),
            )
        except httpx.TimeoutException as exc:
            raise UpstreamError("timeout") from exc
        except httpx.HTTPError as exc:
            raise UpstreamError("network") from exc
        _raise_for(r)
        try:
            value = r.json()["value"]
            if not isinstance(value, list):
                raise TypeError
            return value
        except (ValueError, KeyError, TypeError) as exc:
            raise UpstreamError("invalid_response") from exc


class CohereReranker:
    def __init__(
        self, http: httpx.AsyncClient, endpoint: str, api_key: str, model: str, path: str, timeout: float
    ) -> None:
        self._http = http
        self._url = endpoint.rstrip("/") + path
        self._api_key = api_key
        self._model = model
        self._timeout = timeout

    async def rerank(self, query: str, documents: list[str], top_n: int) -> list[tuple[int, float]]:
        """Returns (document index, relevance score) best first."""
        try:
            r = await self._http.post(
                self._url,
                json={"model": self._model, "query": query, "documents": documents, "top_n": top_n},
                headers={"Authorization": f"Bearer {self._api_key}"},
                timeout=self._timeout,
            )
        except httpx.TimeoutException as exc:
            raise UpstreamError("timeout") from exc
        except httpx.HTTPError as exc:
            raise UpstreamError("network") from exc
        _raise_for(r)
        try:
            results = r.json()["results"]
            ranked = [(int(x["index"]), float(x["relevance_score"])) for x in results]
        except (ValueError, KeyError, TypeError) as exc:
            raise UpstreamError("invalid_response") from exc
        if any(not 0 <= i < len(documents) for i, _ in ranked):
            raise UpstreamError("invalid_response")
        return ranked


class NoAuth:
    async def headers(self) -> dict[str, str]:
        return {}


class GraphBuilderClient:
    """Calls GraphBuilder's graph-only endpoint. It never searches the document indexes itself;
    it returns approved facts and the ids of the chunks that support them."""

    def __init__(self, http: httpx.AsyncClient, base_url: str, auth: HeaderProvider | None = None) -> None:
        self._http = http
        self._base = base_url.rstrip("/")
        self._auth = auth or NoAuth()

    async def graph_retrieve(self, workspace: str, body: dict[str, Any], timeout: float) -> dict[str, Any]:
        try:
            r = await self._http.post(
                f"{self._base}/api/workspaces/{workspace}/graph/retrieve",
                json=body,
                headers=await self._auth.headers(),
                timeout=timeout,
            )
        except httpx.TimeoutException as exc:
            raise UpstreamError("timeout") from exc
        except httpx.HTTPError as exc:
            raise UpstreamError("network") from exc
        if r.status_code == 404:
            raise UpstreamError("workspace_or_route_not_found")
        _raise_for(r)
        try:
            data = r.json()
            if not isinstance(data.get("chunks"), list) or not isinstance(data.get("facts"), list):
                raise TypeError
            return data
        except (ValueError, TypeError, AttributeError) as exc:
            raise UpstreamError("invalid_response") from exc
